use super::binding::{Binding, Holds};
use super::number::is_plain_number;
use crate::file_kind::FileKind;
use crate::source::syntax::Place;

const PARAMETER_LISTS: [&str; 2] = ["parameters", "lambda_parameters"];
const MAX_TARGET_PARTS: usize = 32;
const CONSTRUCTOR: &str = "__init__";
const LOOPS: [&str; 2] = ["for_statement", "for_in_clause"];
const TYPE_VAR_CONSTRUCTORS: [&str; 3] = ["TypeVar", "ParamSpec", "TypeVarTuple"];
const TYPING_RECEIVERS: [&str; 3] = ["typing", "typing_extensions", "t"];

fn holds_a_plain_number(holder: Place) -> bool {
    holder.field("right").or(holder.field("value")).is_some_and(|value| is_plain_number(value.text()))
}

fn is_plain_truth(value: Place) -> bool {
    matches!(value.kind(), "true" | "false" | "not_operator" | "comparison_operator")
}

fn is_truth(value: Place) -> bool {
    let mut waiting = vec![value];
    while let Some(operand) = waiting.pop() {
        if operand.kind() == "parenthesized_expression" {
            waiting.extend(operand.children().filter(|child| child.is_named() && child.kind() != "comment"));
            continue;
        }
        if operand.kind() == "boolean_operator" {
            waiting.extend(["left", "right"].into_iter().filter_map(|side| operand.field(side)));
            continue;
        }
        if !is_plain_truth(operand) {
            return false;
        }
    }
    true
}

fn is_in_a_function(place: Place) -> bool {
    std::iter::successors(place.parent(), |outer| outer.parent()).any(|outer| outer.kind() == "function_definition")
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

fn holds_a_truth(holder: Place) -> bool {
    let is_local_binding = holder.kind() == "named_expression" || (holder.kind() == "assignment" && is_in_a_function(holder));
    let is_parameter_default = matches!(holder.kind(), "default_parameter" | "typed_default_parameter");
    (is_local_binding || is_parameter_default) && rhs_of(holder).is_some_and(is_truth)
}

fn unpacked_holds_truth(name: Place, target: Place, holder: Place) -> bool {
    if target.kind() != "pattern_list" || holder.kind() != "assignment" || !is_in_a_function(holder) {
        return false;
    }
    let Some(index) = target.children().filter(|child| child.is_named()).position(|child| child == name) else {
        return false;
    };
    let Some(right) = rhs_of(holder).filter(|value| matches!(value.kind(), "expression_list" | "tuple")) else {
        return false;
    };
    right.children().filter(|child| child.is_named()).nth(index).is_some_and(is_truth)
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

fn is_in_a_derived_class(member: Place) -> bool {
    let undecorated = member.parent().filter(|parent| parent.kind() == "decorated_definition").unwrap_or(member);
    let class = undecorated.parent().and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.is_some_and(|owner| owner.field("superclasses").is_some())
}

fn is_read_by_a_tool(assignment: Place) -> bool {
    assignment.kind() == "assignment" && assignment.is_in_a_file_of(FileKind::ToolSettings) && !is_in_a_function(assignment)
}

fn is_named_by_its_caller(holder: Place) -> bool {
    let Some(parent) = holder.parent() else {
        return false;
    };
    match parent.kind() {
        "expression_statement" => is_in_a_derived_class(parent),
        "parameters" if holder.is_in_a_file_of(FileKind::Test) => true,
        "parameters" => parent.parent().is_some_and(|method| method.field("name").is_some_and(|name| name.text() != CONSTRUCTOR) && is_in_a_derived_class(method)),
        _ => false,
    }
}

fn held_by(holder: Place) -> Holds {
    match holder.field("type").map(Place::text) {
        Some("bool" | "builtins.bool" | "Optional[bool]" | "bool | None" | "None | bool") => Holds::Truth,
        Some("int" | "float") if !is_read_by_a_tool(holder) => Holds::Number,
        Some(_) if holds_a_truth(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Truth,
        None if holds_a_truth(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Truth,
        None if holds_a_plain_number(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn assigned<'source>(name: Place<'source>, target: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !target.is_field("left") || (holder.kind() == "assignment" && is_type_var_assignment(name, holder)) {
        return None;
    }
    let is_counter = target == name || target.children().take(MAX_TARGET_PARTS).any(|part| part.kind() == "tuple_pattern");
    let base_holds = held_by(holder);
    let holds =
        if matches!(base_holds, Holds::Anything) && unpacked_holds_truth(name, target, holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) { Holds::Truth } else { base_holds };
    let named = Binding::of(name.text()).holding(holds).counting(is_counter && LOOPS.contains(&holder.kind()));
    match holder.kind() {
        "assignment" => Some(Binding { is_bare_field: holder.field("right").is_none(), ..named }),
        kind if LOOPS.contains(&kind) => Some(named),
        _ => None,
    }
}

fn is_parameter(place: Place) -> bool {
    place.parent().is_some_and(|parent| PARAMETER_LISTS.contains(&parent.kind()) || (parent.kind() == "typed_parameter" && !place.is_field("type")))
}

pub fn binding_at(name: Place) -> Option<Binding> {
    let holder = name.parent()?;
    let named = Binding::of(name.text());
    match holder.kind() {
        "assignment" | "for_statement" | "for_in_clause" => assigned(name, name, holder),
        "pattern_list" => assigned(name, holder, holder.parent()?),
        "typed_parameter" if !name.is_field("type") => Some(named.holding(held_by(holder))),
        "typed_default_parameter" | "default_parameter" if name.is_field("name") => Some(named.holding(held_by(holder))),
        "list_splat_pattern" | "dictionary_splat_pattern" => is_parameter(holder).then_some(named),
        "parameters" | "lambda_parameters" | "as_pattern_target" => Some(named),
        "function_definition" if name.is_field("name") => Some(named),
        "named_expression" if name.is_field("name") => Some(named.holding(held_by(holder))),
        "as_pattern" if name.previous_sibling().is_some_and(|word| word.kind() == "as") => Some(named),
        "aliased_import" if name.is_field("alias") => Some(named),
        _ => None,
    }
}
