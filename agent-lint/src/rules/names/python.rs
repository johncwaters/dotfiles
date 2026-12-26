use super::binding::{Binding, Holds};
use super::number::is_plain_number;
use crate::file_kind::FileKind;
use crate::source::syntax::Place;

const PARAMETER_LISTS: [&str; 2] = ["parameters", "lambda_parameters"];
const MAX_TARGET_PARTS: usize = 32;
const CONSTRUCTOR: &str = "__init__";
const LOOPS: [&str; 2] = ["for_statement", "for_in_clause"];

fn holds_a_plain_number(holder: Place) -> bool {
    holder.field("right").or(holder.field("value")).is_some_and(|value| is_plain_number(value.text()))
}

fn is_in_a_derived_class(member: Place) -> bool {
    let undecorated = member.parent().filter(|parent| parent.kind() == "decorated_definition").unwrap_or(member);
    let class = undecorated.parent().and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.is_some_and(|owner| owner.field("superclasses").is_some())
}

fn is_read_by_a_tool(assignment: Place) -> bool {
    let is_in_a_function = || std::iter::successors(assignment.parent(), |outer| outer.parent()).any(|outer| outer.kind() == "function_definition");
    assignment.kind() == "assignment" && assignment.is_in_a_file_of(FileKind::ToolSettings) && !is_in_a_function()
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
        Some("bool") => Holds::Truth,
        Some("int" | "float") if !is_read_by_a_tool(holder) => Holds::Number,
        None if holds_a_plain_number(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn assigned<'source>(name: Place<'source>, target: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !target.is_field("left") {
        return None;
    }
    let is_counter = target == name || target.children().take(MAX_TARGET_PARTS).any(|part| part.kind() == "tuple_pattern");
    let named = Binding::of(name.text()).holding(held_by(holder)).counting(is_counter && LOOPS.contains(&holder.kind()));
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
        "function_definition" | "named_expression" if name.is_field("name") => Some(named),
        "as_pattern" if name.previous_sibling().is_some_and(|word| word.kind() == "as") => Some(named),
        "aliased_import" if name.is_field("alias") => Some(named),
        _ => None,
    }
}
