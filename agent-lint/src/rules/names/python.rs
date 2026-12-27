use super::binding::{Binding, Holds};
use super::number::{is_plain_number, is_zero_literal};
use super::python_context::{
    EXTRA_NODES, PythonTreeContext, UNPACK_TARGETS, collect_python_tree_context, coordinate_container_of, is_derived_override_parameters, is_in_a_derived_class, is_in_a_typed_dict,
};
use super::words;
use crate::file_kind::FileKind;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

const PARAMETER_LISTS: [&str; 2] = ["parameters", "lambda_parameters"];
const MAX_TARGET_PARTS: usize = 32;
const LOOPS: [&str; 2] = ["for_statement", "for_in_clause"];
const DESTRUCTURE_PATTERNS: [&str; 4] = ["pattern_list", "tuple_pattern", "list_pattern", "list_splat_pattern"];
const UNPACK_SOURCES: [&str; 3] = ["expression_list", "tuple", "list"];
const SPLAT_KINDS: [&str; 3] = ["list_splat_pattern", "list_splat", "parenthesized_list_splat"];
const MATCH_PATTERNS: [&str; 6] = ["case_pattern", "union_pattern", "list_pattern", "tuple_pattern", "splat_pattern", "as_pattern"];
const TYPE_VAR_CONSTRUCTORS: [&str; 3] = ["TypeVar", "ParamSpec", "TypeVarTuple"];
const TYPING_RECEIVERS: [&str; 3] = ["typing", "typing_extensions", "t"];

fn is_python_truth(value: Place) -> bool {
    let mut pending = vec![value];
    while let Some(current) = pending.pop() {
        match current.kind() {
            "parenthesized_expression" => pending.extend(current.children().find(|child| child.is_named() && !EXTRA_NODES.contains(&child.kind()))),
            "true" | "false" | "not_operator" | "comparison_operator" => {}
            "boolean_operator" => {
                pending.extend(current.field("left"));
                pending.extend(current.field("right"));
            }
            _ => return false,
        }
    }
    true
}

fn rhs_of(holder: Place<'_>) -> Option<Place<'_>> {
    let mut value = holder.field("right").or(holder.field("value"))?;
    for _ in 0..16 {
        if value.kind() != "assignment" {
            break;
        }
        value = value.field("right")?;
    }
    Some(value)
}

fn holds_a_plain_number(holder: Place) -> bool {
    holder.field("right").or(holder.field("value")).is_some_and(|value| is_plain_number(value.text()))
}

fn holds_a_truth(holder: Place) -> bool {
    rhs_of(holder).is_some_and(is_python_truth)
}

fn is_in_a_function(place: Place) -> bool {
    std::iter::successors(place.parent(), |outer| outer.parent()).any(|outer| outer.kind() == "function_definition")
}

fn filtered_children<'tree>(node: Place<'tree>) -> Option<Vec<Place<'tree>>> {
    let items: Vec<Place<'tree>> = node.children().filter(|child| child.is_named() && !EXTRA_NODES.contains(&child.kind())).collect();
    if items.iter().any(|child| SPLAT_KINDS.contains(&child.kind())) {
        return None;
    }
    Some(items)
}

fn unpacked_holds_truth(name: Place, target: Place, holder: Place) -> bool {
    if holder.kind() != "assignment" {
        return false;
    }
    let mut steps = Vec::new();
    let mut current = name;
    for _ in 0..8 {
        let Some(parent) = current.parent() else {
            return false;
        };
        if !UNPACK_TARGETS.contains(&parent.kind()) {
            return false;
        }
        let Some(siblings) = filtered_children(parent) else {
            return false;
        };
        let Some(index) = siblings.iter().position(|child| *child == current) else {
            return false;
        };
        steps.push((index, siblings.len()));
        if parent == target {
            break;
        }
        current = parent;
    }
    if steps.is_empty() {
        return false;
    }
    let Some(mut value) = rhs_of(holder) else {
        return false;
    };
    for (index, expected_len) in steps.into_iter().rev() {
        value = value.unwrap_kinds_ignoring(&["parenthesized_expression"], &EXTRA_NODES);
        if !UNPACK_SOURCES.contains(&value.kind()) {
            return false;
        }
        let Some(items) = filtered_children(value) else {
            return false;
        };
        if items.len() != expected_len {
            return false;
        }
        value = items[index];
    }
    is_python_truth(value)
}

fn is_type_var_assignment(name: Place, holder: Place) -> bool {
    if is_in_a_function(holder) {
        return false;
    }
    let head = name.text().trim_start_matches('_').split('_').next().unwrap_or_default();
    if !head.starts_with(|ch: char| ch.is_ascii_uppercase()) || head.len() > 2 {
        return false;
    }
    let Some(right) = holder.field("right").filter(|value| value.kind() == "call") else {
        return false;
    };
    let Some(function) = right.field("function") else {
        return false;
    };
    let is_typing_receiver = function.field("object").is_none_or(|object| TYPING_RECEIVERS.contains(&object.text()));
    let callee = function.field("attribute").unwrap_or(function).text();
    is_typing_receiver && TYPE_VAR_CONSTRUCTORS.contains(&callee)
}

fn is_all_caps_constant(name: &str) -> bool {
    name.bytes().any(|byte| byte.is_ascii_uppercase()) && name.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_in_meta_class(assignment: Place) -> bool {
    let class = assignment.parent().filter(|parent| parent.kind() == "expression_statement").and_then(Place::parent).and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.and_then(|owner| owner.field("name")).is_some_and(|name| name.text() == "Meta")
}

fn is_read_by_a_tool(assignment: Place) -> bool {
    assignment.kind() == "assignment" && assignment.is_in_a_file_of(FileKind::ToolSettings) && !is_in_a_function(assignment)
}

fn is_named_by_its_caller(holder: Place, context: &PythonTreeContext) -> bool {
    let Some(parent) = holder.parent() else {
        return false;
    };
    match parent.kind() {
        "expression_statement" => is_in_a_derived_class(parent, context),
        "parameters" if holder.is_in_a_file_of(FileKind::Test) => true,
        "parameters" => is_derived_override_parameters(parent, context),
        _ => false,
    }
}

fn is_exempt_boolean(holder: Place, name_text: &str, context: &PythonTreeContext) -> bool {
    is_all_caps_constant(name_text) || is_in_meta_class(holder) || is_read_by_a_tool(holder) || is_named_by_its_caller(holder, context)
}

fn is_final_annotation(holder: Place) -> bool {
    holder.field("type").map(Place::text).is_some_and(|text| {
        let trimmed = text.trim();
        trimmed == "Final" || trimmed.ends_with(".Final") || trimmed.starts_with("Final[") || trimmed.contains(".Final[")
    })
}

fn is_constant_zero(holder: Place, name_text: &str) -> bool {
    holder.kind() == "assignment" && (is_all_caps_constant(name_text) || is_final_annotation(holder)) && rhs_of(holder).is_some_and(|value| is_zero_literal(value.text()))
}

fn held_by(holder: Place, name_text: &str, context: &PythonTreeContext) -> Holds {
    if is_constant_zero(holder, name_text) {
        return Holds::Anything;
    }
    match holder.field("type").map(Place::text) {
        Some("bool" | "builtins.bool" | "Optional[bool]" | "bool | None" | "None | bool") => Holds::Truth,
        Some("int" | "float") if !is_read_by_a_tool(holder) => Holds::Number,
        Some(_) if holds_a_truth(holder) && !is_exempt_boolean(holder, name_text, context) => Holds::Truth,
        None if holds_a_truth(holder) && !is_exempt_boolean(holder, name_text, context) => Holds::Truth,
        None if holds_a_plain_number(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder, context) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn assigned_holds(name: Place, target: Place, holder: Place, context: &PythonTreeContext) -> Holds {
    if target == name {
        return held_by(holder, name.text(), context);
    }
    if unpacked_holds_truth(name, target, holder) && !is_exempt_boolean(holder, name.text(), context) {
        return Holds::Truth;
    }
    Holds::Anything
}

fn is_enumerate_counter(name: Place, target: Place, holder: Place) -> bool {
    let Some(right) = holder.field("right").filter(|right| right.kind() == "call") else {
        return false;
    };
    let is_enumerate = right.field("function").is_some_and(|callee| matches!(callee.text(), "enumerate" | "builtins.enumerate"));
    is_enumerate && target.children().find(|child| child.is_named()) == Some(name)
}

fn assigned<'source>(name: Place<'source>, target: Place<'source>, holder: Place<'source>, context: &PythonTreeContext) -> Option<Binding<'source>> {
    if !target.is_field("left") || (holder.kind() == "assignment" && is_type_var_assignment(name, holder)) {
        return None;
    }
    if holder.kind() == "assignment" && is_in_a_typed_dict(holder, context) {
        return None;
    }
    let is_loop = LOOPS.contains(&holder.kind());
    let is_counter = is_loop && (target == name || is_enumerate_counter(name, target, holder) || target.children().take(MAX_TARGET_PARTS).any(|part| part.kind() == "tuple_pattern"));
    let named = Binding::of(name.text()).holding(assigned_holds(name, target, holder, context)).counting(is_counter);
    match holder.kind() {
        "assignment" => Some(Binding { is_bare_field: holder.field("right").is_none(), ..named }),
        kind if LOOPS.contains(&kind) => Some(named),
        _ => None,
    }
}

fn parameter_list_of(place: Place) -> Option<Place> {
    let parent = place.parent()?;
    if PARAMETER_LISTS.contains(&parent.kind()) {
        return Some(parent);
    }
    if parent.kind() == "typed_parameter" && !place.is_field("type") {
        return parent.parent().filter(|grandparent| PARAMETER_LISTS.contains(&grandparent.kind()));
    }
    None
}

fn climb_destructure<'source>(name: Place<'source>, context: &PythonTreeContext) -> Option<Binding<'source>> {
    let mut current = name;
    for _ in 0..8 {
        let parent = current.parent()?;
        if DESTRUCTURE_PATTERNS.contains(&parent.kind()) {
            current = parent;
            continue;
        }
        if matches!(parent.kind(), "assignment" | "for_statement" | "for_in_clause") {
            return assigned(name, current, parent, context);
        }
        return None;
    }
    None
}

fn is_in_case_clause(place: Place) -> bool {
    std::iter::successors(Some(place), |node| node.parent()).take(10).any(|node| node.kind() == "case_clause")
}

fn match_capture<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if name.text() == "_" || is_all_caps_constant(name.text()) || !is_in_case_clause(holder) {
        return None;
    }
    match holder.kind() {
        "dotted_name" => {
            let is_single_name = holder.children().filter(|child| child.is_named()).count() == 1;
            let parent = is_single_name.then(|| holder.parent()).flatten()?;
            let is_capture_holder = match parent.kind() {
                "case_pattern" | "union_pattern" => true,
                "keyword_pattern" => parent.children().filter(|child| child.is_named()).nth(1) == Some(holder),
                _ => false,
            };
            is_capture_holder.then(|| Binding::of(name.text()))
        }
        "as_pattern" => name.previous_sibling().is_some_and(|word| word.kind() == "as").then(|| Binding::of(name.text())),
        "keyword_pattern" => (holder.children().filter(|child| child.is_named()).nth(1) == Some(name)).then(|| Binding::of(name.text())),
        "class_pattern" => (holder.children().find(|child| child.is_named()) != Some(name)).then(|| Binding::of(name.text())),
        kind if MATCH_PATTERNS.contains(&kind) => Some(Binding::of(name.text())),
        _ => None,
    }
}

fn self_field_assignment<'source>(name: Place<'source>, attribute: Place<'source>, context: &PythonTreeContext) -> Option<Binding<'source>> {
    if !name.is_field("attribute") || !attribute.field("object").is_some_and(|receiver| receiver.text() == "self") {
        return None;
    }
    let assignment = attribute.parent().filter(|parent| parent.kind() == "assignment" && attribute.is_field("left"))?;
    let in_derived =
        std::iter::successors(assignment.parent(), |outer| outer.parent()).find(|outer| outer.kind() == "class_definition").is_some_and(|owner| context.derived_class_starts.contains(&owner.start()));
    if in_derived {
        return None;
    }
    Some(Binding::of(name.text()).holding(held_by(assignment, name.text(), context)))
}

fn is_data_bool_param(name: Place<'_>, holder: Place<'_>, holds: Holds, context: &PythonTreeContext, bool_param_counts: &mut HashMap<usize, usize>) -> bool {
    if holds != Holds::Truth || holder.kind() != "typed_parameter" {
        return false;
    }
    let Some(parameters) = holder.parent().filter(|node| node.kind() == "parameters") else {
        return false;
    };
    let Some(function) = parameters.parent().filter(|node| node.kind() == "function_definition") else {
        return false;
    };
    let Some(function_name) = function.field("name").map(Place::text) else {
        return false;
    };
    let bool_count = *bool_param_counts.entry(parameters.id()).or_insert_with(|| {
        parameters
            .children()
            .filter(|child| matches!(child.kind(), "typed_parameter" | "typed_default_parameter" | "default_parameter") && held_by(*child, "", context) == Holds::Truth)
            .take(2)
            .count()
    });
    words::is_bool_data_parameter(function_name, name.text(), bool_count)
}

fn binding_at<'source>(name: Place<'source>, context: &PythonTreeContext, bool_param_counts: &mut HashMap<usize, usize>) -> Option<Binding<'source>> {
    let holder = name.parent()?;
    let named = Binding::of(name.text());
    let is_coordinate = matches!(name.text(), "x" | "y" | "z") && coordinate_container_of(name).is_some_and(|container| context.coordinate_containers.contains(&container));
    let binding = match holder.kind() {
        "assignment" | "for_statement" | "for_in_clause" => assigned(name, name, holder, context),
        "attribute" => self_field_assignment(name, holder, context),
        "list_splat_pattern" => parameter_list_of(holder)
            .filter(|params| !is_derived_override_parameters(*params, context))
            .map(|_| named)
            .or_else(|| climb_destructure(name, context))
            .or_else(|| match_capture(name, holder)),
        kind if DESTRUCTURE_PATTERNS.contains(&kind) => climb_destructure(name, context).or_else(|| match_capture(name, holder)),
        "typed_parameter" if !name.is_field("type") => (!holder.parent().is_some_and(|params| is_derived_override_parameters(params, context))).then(|| {
            let holds = held_by(holder, name.text(), context);
            named.holding(holds).with_data_bool(is_data_bool_param(name, holder, holds, context, bool_param_counts))
        }),
        "typed_default_parameter" | "default_parameter" if name.is_field("name") => {
            (!holder.parent().is_some_and(|params| is_derived_override_parameters(params, context))).then(|| named.holding(held_by(holder, name.text(), context)))
        }
        "dictionary_splat_pattern" => parameter_list_of(holder).filter(|params| !is_derived_override_parameters(*params, context)).map(|_| named),
        "parameters" => (!is_derived_override_parameters(holder, context)).then_some(named),
        "lambda_parameters" | "as_pattern_target" => Some(named),
        "function_definition" if name.is_field("name") => Some(named),
        "named_expression" if name.is_field("name") => Some(named.holding(held_by(holder, name.text(), context))),
        "aliased_import" if name.is_field("alias") => Some(named),
        "dotted_name" | "case_pattern" | "union_pattern" | "splat_pattern" | "as_pattern" | "keyword_pattern" | "class_pattern" => match_capture(name, holder),
        _ => None,
    };
    binding.map(|known| known.with_coordinate(is_coordinate))
}

pub fn offsets_in<'tree>(tree: &'tree SyntaxTree<'tree>, is_refused: fn(&Binding<'tree>) -> bool) -> Vec<usize> {
    let context = collect_python_tree_context(tree);
    let mut bool_param_counts = HashMap::new();
    tree.places().filter(|place| place.kind() == "identifier" && binding_at(*place, &context, &mut bool_param_counts).is_some_and(|known| is_refused(&known))).map(Place::start).collect()
}
