use super::binding::{Binding, Holds};
use super::number::{is_plain_number, is_zero_literal};
use super::words;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const SCRIPT_NAMES: [&str; 3] = ["identifier", "property_identifier", "private_property_identifier"];

const COMPARISONS: [&str; 10] = ["===", "!==", "==", "!=", "<", "<=", ">", ">=", "in", "instanceof"];
const NAMED_FUNCTIONS: [&str; 5] = ["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "function_signature"];
const SIGNATURES_WITHOUT_BODY: [&str; 4] = ["call_signature", "method_signature", "construct_signature", "abstract_method_signature"];
const TYPES_THAT_DICTATE: [&str; 3] = ["function_type", "constructor_type", "function_signature"];
const TRUTH_LITERALS: [&str; 2] = ["true", "false"];
const NAMES_A_FRAMEWORK_READS: [&str; 2] = ["maxDuration", "streamTimeout"];
const TEST_CALLS: [&str; 2] = ["test", "t.test"];

fn is_plain_truth(value: Place) -> bool {
    match value.kind() {
        "true" | "false" => true,
        "unary_expression" => value.operator() == Some("!"),
        "binary_expression" => value.operator().is_some_and(|operator| COMPARISONS.contains(&operator)),
        _ => false,
    }
}

fn is_truth(value: Place) -> bool {
    let mut waiting = vec![value];
    while let Some(operand) = waiting.pop() {
        if operand.kind() == "parenthesized_expression" {
            waiting.extend(operand.children().filter(|child| child.is_named() && child.kind() != "comment"));
            continue;
        }
        if matches!(operand.operator(), Some("&&" | "||")) {
            waiting.extend(["left", "right"].into_iter().filter_map(|side| operand.field(side)));
            continue;
        }
        if !is_plain_truth(operand) {
            return false;
        }
    }
    true
}

fn holds_value(value: Place) -> Holds {
    if is_truth(value) {
        return Holds::Truth;
    }
    if is_plain_number(value.text()) {
        return Holds::Number;
    }
    Holds::Anything
}

fn held_by(holder: Place) -> Holds {
    if let Some(annotation) = holder.field("type") {
        return match annotation.text().trim_start_matches(':').trim() {
            "boolean" => Holds::Truth,
            "number" => Holds::Number,
            _ => Holds::Anything,
        };
    }
    holder.field("value").map_or(Holds::Anything, holds_value)
}

fn is_counting(declaration: Place) -> bool {
    declaration.is_field("initializer") && declaration.first_child().is_some_and(|keyword| keyword.kind() != "const")
}

fn declared<'source>(name: Place<'source>, declarator: Place<'source>) -> Option<Binding<'source>> {
    let declaration = declarator.parent()?;
    let is_exported = declaration.parent().is_some_and(|parent| parent.kind() == "export_statement");
    let is_const = declaration.first_child().is_some_and(|keyword| keyword.kind() == "const");
    let is_a_truth_literal = declarator.field("value").is_some_and(|value| TRUTH_LITERALS.contains(&value.kind()));
    let is_const_zero = is_const && declarator.field("value").is_some_and(|value| is_zero_literal(value.text()));
    let holds = match held_by(declarator) {
        Holds::Truth if is_exported && is_a_truth_literal => Holds::Anything,
        Holds::Number if is_const_zero || (is_exported && NAMES_A_FRAMEWORK_READS.contains(&name.text())) => Holds::Anything,
        written => written,
    };
    Some(Binding::of(name.text()).holding(holds).counting(is_counting(declaration)))
}

fn is_test_context(name: &str, handler: Place) -> bool {
    let is_test_call = |call: Place| call.kind() == "call_expression" && call.field("function").is_some_and(|callee| TEST_CALLS.contains(&callee.text()));
    let is_later_argument = || handler.kind() == "arrow_function" && handler.parent().is_some_and(|arguments| arguments.kind() == "arguments" && arguments.parent().is_some_and(is_test_call));
    name == "t" && is_later_argument() && handler.previous_sibling().is_some_and(|sibling| sibling.kind() == ",")
}

fn collect_imported_names<'tree>(tree: &'tree SyntaxTree<'tree>) -> HashSet<&'tree str> {
    let mut imported = HashSet::new();
    for place in tree.places() {
        if place.kind() == "import_clause" || place.kind() == "namespace_import" {
            imported.extend(place.children().find(|child| child.kind() == "identifier").map(Place::text));
        }
        if place.kind() == "import_specifier" {
            imported.extend(place.field("alias").or_else(|| place.field("name")).map(Place::text));
        }
        if place.kind() == "import_alias" {
            imported.extend(place.children().find(|child| child.kind() == "identifier").map(Place::text));
        }
    }
    imported
}

fn implemented_type_root(node: Place<'_>) -> Option<&str> {
    let mut current = node;
    for _ in 0..8 {
        match current.kind() {
            "generic_type" => current = current.field("name")?,
            "nested_type_identifier" => current = current.children().find(|child| child.is_named())?,
            "type_identifier" | "identifier" => return Some(current.text()),
            _ => return None,
        }
    }
    None
}

fn class_implements_imported_interface(class_node: Place<'_>, imported_names: &HashSet<&str>) -> bool {
    let Some(heritage) = class_node.children().find(|part| part.kind() == "class_heritage") else {
        return false;
    };
    let Some(implements) = heritage.children().find(|part| part.kind() == "implements_clause") else {
        return false;
    };
    implements.children().filter(|child| child.is_named()).filter_map(implemented_type_root).any(|root| imported_names.contains(root))
}

fn collect_imported_interface_classes(tree: &SyntaxTree<'_>, imported_names: &HashSet<&str>) -> HashSet<usize> {
    tree.places().filter(|place| matches!(place.kind(), "class_declaration" | "class") && class_implements_imported_interface(*place, imported_names)).map(Place::start).collect()
}

fn is_private_member(name: Place<'_>, holder: Place<'_>) -> bool {
    name.kind() == "private_property_identifier" || holder.children().any(|part| part.kind() == "accessibility_modifier" && part.text() == "private")
}

fn is_public_constructor_property(parameter: Place<'_>, owner: Place<'_>, imported_classes: &HashSet<usize>) -> bool {
    if owner.kind() != "method_definition" || !owner.field("name").is_some_and(|name| name.text() == "constructor") {
        return false;
    }
    let has_property_modifier = parameter.children().any(|part| matches!(part.kind(), "accessibility_modifier" | "readonly" | "override_modifier"));
    let is_private = parameter.children().any(|part| part.kind() == "accessibility_modifier" && part.text() == "private");
    if !has_property_modifier || is_private {
        return false;
    }
    owner.parent().and_then(Place::parent).is_some_and(|class_node| imported_classes.contains(&class_node.start()))
}

fn function_name_of(owner: Place<'_>) -> Option<&str> {
    if let Some(name) = owner.field("name") {
        return Some(name.text());
    }
    if owner.kind() == "arrow_function"
        && let Some(declarator) = owner.parent().filter(|node| node.kind() == "variable_declarator")
    {
        return declarator.field("name").filter(|node| node.kind() == "identifier").map(Place::text);
    }
    None
}

fn is_data_bool_param(name: Place<'_>, parameter: Place<'_>, owner: Place<'_>, holds: Holds, bool_param_counts: &mut HashMap<usize, usize>) -> bool {
    if holds != Holds::Truth || parameter.kind() != "required_parameter" {
        return false;
    }
    let Some(parameters) = parameter.parent() else {
        return false;
    };
    let Some(function_name) = function_name_of(owner) else {
        return false;
    };
    let bool_count = *bool_param_counts
        .entry(parameters.id())
        .or_insert_with(|| parameters.children().filter(|child| matches!(child.kind(), "required_parameter" | "optional_parameter") && held_by(*child) == Holds::Truth).take(2).count());
    words::is_bool_data_parameter(function_name, name.text(), bool_count)
}

fn taken<'source>(name: Place<'source>, parameter: Place<'source>, imported_classes: &HashSet<usize>, bool_param_counts: &mut HashMap<usize, usize>) -> Option<Binding<'source>> {
    let parameters = parameter.parent()?;
    let owner = parameters.parent()?;
    let is_alone = parameters.children().filter(|child| child.is_named()).nth(1).is_none();
    if SIGNATURES_WITHOUT_BODY.contains(&owner.kind()) || (is_alone && is_test_context(name.text(), owner)) || is_public_constructor_property(parameter, owner, imported_classes) {
        return None;
    }
    let holds = if TYPES_THAT_DICTATE.contains(&owner.kind()) { Holds::Anything } else { held_by(parameter) };
    let is_data_bool = is_data_bool_param(name, parameter, owner, holds, bool_param_counts);
    Some(Binding::of(name.text()).holding(holds).with_data_bool(is_data_bool))
}

fn walked<'source>(name: Place<'source>, for_loop: Place<'source>) -> Option<Binding<'source>> {
    let keyword = for_loop.field("kind")?;
    Some(Binding::of(name.text()).counting(keyword.kind() != "const"))
}

fn has_a_base_class(member: Place) -> bool {
    let class = member.parent().and_then(Place::parent);
    class.is_some_and(|owner| owner.children().find(|part| part.kind() == "class_heritage").is_some_and(|heritage| heritage.children().any(|part| part.kind() == "extends_clause")))
}

fn member<'source>(name: Place<'source>, holder: Place<'source>, imported_classes: &HashSet<usize>) -> Option<Binding<'source>> {
    let is_in_an_object = holder.parent().is_some_and(|owner| owner.kind() == "object");
    if is_in_an_object || holder.children().any(|part| part.kind() == "override_modifier") {
        return None;
    }
    let class_node = holder.parent().and_then(Place::parent);
    if !is_private_member(name, holder) && class_node.is_some_and(|owner| imported_classes.contains(&owner.start())) {
        return None;
    }
    let is_readonly_zero =
        holder.kind() == "public_field_definition" && holder.children().any(|part| part.kind() == "readonly") && holder.field("value").is_some_and(|value| is_zero_literal(value.text()));
    let holds = if holder.kind() == "public_field_definition" && !has_a_base_class(holder) && !is_readonly_zero { held_by(holder) } else { Holds::Anything };
    Some(Binding::of(name.text()).holding(holds))
}

fn is_in_binding_pattern(place: Place) -> bool {
    std::iter::successors(Some(place), |node| node.parent())
        .take(12)
        .any(|node| matches!(node.kind(), "variable_declarator" | "required_parameter" | "optional_parameter" | "for_in_statement" | "catch_clause"))
}

fn is_entries_counter(name: Place, array_pattern: Place) -> bool {
    let Some(for_loop) = array_pattern.parent().filter(|parent| parent.kind() == "for_in_statement" && array_pattern.is_field("left")) else {
        return false;
    };
    let Some(call) = for_loop.field("right").filter(|right| right.kind() == "call_expression") else {
        return false;
    };
    let Some(callee) = call.field("function").filter(|node| node.kind() == "member_expression") else {
        return false;
    };
    let is_entries = callee.field("property").is_some_and(|prop| prop.text() == "entries") && callee.field("object").is_some_and(|owner| owner.text() != "Object");
    is_entries && array_pattern.children().find(|child| child.is_named()) == Some(name)
}

fn array_element_holds(name: Place, array_pattern: Place) -> Holds {
    let Some(declarator) = array_pattern.parent().filter(|parent| parent.kind() == "variable_declarator") else {
        return Holds::Anything;
    };
    let Some(array) = declarator.field("value").filter(|value| value.kind() == "array") else {
        return Holds::Anything;
    };
    let Some(position) = array_pattern.children().filter(|child| child.is_named()).position(|child| child == name) else {
        return Holds::Anything;
    };
    array.children().filter(|child| child.is_named()).nth(position).map_or(Holds::Anything, holds_value)
}

fn assigned_truth<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !name.is_field("left") || holder.operator() != Some("=") {
        return None;
    }
    let holds = holder.field("right").map_or(Holds::Anything, holds_value);
    (holds == Holds::Truth).then(|| Binding::of(name.text()).holding(holds))
}

fn coordinate_container_of(name: Place<'_>) -> Option<usize> {
    let holder = name.parent()?;
    match holder.kind() {
        "variable_declarator" if name.is_field("name") => {
            let declaration = holder.parent()?;
            let outer = declaration.parent()?;
            if outer.kind() == "export_statement" { outer.parent().map(Place::id) } else { Some(outer.id()) }
        }
        "required_parameter" | "optional_parameter" if name.is_field("pattern") => holder.parent().map(Place::id),
        "public_field_definition" if name.is_field("name") => holder.parent().map(Place::id),
        "array_pattern" if is_in_binding_pattern(holder) => Some(holder.id()),
        _ => None,
    }
}

fn collect_coordinate_containers(tree: &SyntaxTree<'_>) -> HashSet<usize> {
    let mut masks: HashMap<usize, u8> = HashMap::new();
    for place in tree.places() {
        if !SCRIPT_NAMES.contains(&place.kind()) {
            continue;
        }
        let bit = match place.text() {
            "x" => 1,
            "y" => 2,
            _ => continue,
        };
        if let Some(container) = coordinate_container_of(place) {
            *masks.entry(container).or_default() |= bit;
        }
    }
    masks.into_iter().filter(|(_, mask)| *mask == 3).map(|(container, _)| container).collect()
}

fn binding_at<'source>(name: Place<'source>, imported_classes: &HashSet<usize>, coordinate_containers: &HashSet<usize>, bool_param_counts: &mut HashMap<usize, usize>) -> Option<Binding<'source>> {
    let holder = name.parent()?;
    let named = Binding::of(name.text());
    let is_coordinate = matches!(name.text(), "x" | "y" | "z") && coordinate_container_of(name).is_some_and(|container| coordinate_containers.contains(&container));
    let binding = match holder.kind() {
        "variable_declarator" if name.is_field("name") => declared(name, holder),
        "required_parameter" | "optional_parameter" if name.is_field("pattern") => taken(name, holder, imported_classes, bool_param_counts),
        "rest_pattern" => {
            if let Some(parameter) = holder.parent().filter(|parent| parent.kind() == "required_parameter") {
                return taken(name, parameter, imported_classes, bool_param_counts);
            }
            is_in_binding_pattern(holder).then_some(named)
        }
        "array_pattern" => is_in_binding_pattern(holder).then(|| named.holding(array_element_holds(name, holder)).counting(is_entries_counter(name, holder))),
        "pair_pattern" if name.is_field("value") => is_in_binding_pattern(holder).then_some(named),
        "assignment_pattern" if name.is_field("left") => {
            let holds = holder.field("right").map_or(Holds::Anything, holds_value);
            is_in_binding_pattern(holder).then(|| named.holding(holds))
        }
        "assignment_expression" => assigned_truth(name, holder),
        "arrow_function" if name.is_field("parameter") => (!is_test_context(name.text(), holder)).then_some(named),
        "catch_clause" if name.is_field("parameter") => Some(named),
        "for_in_statement" if name.is_field("left") => walked(name, holder),
        "method_definition" | "public_field_definition" if name.is_field("name") => member(name, holder, imported_classes),
        kind if NAMED_FUNCTIONS.contains(&kind) && name.is_field("name") => Some(named),
        _ => None,
    };
    binding.map(|known| known.with_coordinate(is_coordinate))
}

pub fn offsets_in<'tree>(tree: &'tree SyntaxTree<'tree>, is_refused: fn(&Binding<'tree>) -> bool) -> Vec<usize> {
    let imported_names = collect_imported_names(tree);
    let imported_classes = collect_imported_interface_classes(tree, &imported_names);
    let coordinate_containers = collect_coordinate_containers(tree);
    let mut bool_param_counts = HashMap::new();
    tree.places()
        .filter(|place| SCRIPT_NAMES.contains(&place.kind()) && binding_at(*place, &imported_classes, &coordinate_containers, &mut bool_param_counts).is_some_and(|known| is_refused(&known)))
        .map(Place::start)
        .collect()
}
