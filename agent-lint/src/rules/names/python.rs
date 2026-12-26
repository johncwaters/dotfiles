use super::binding::{Binding, Holds};
use crate::source::syntax::Place;

const PARAMETER_LISTS: [&str; 2] = ["parameters", "lambda_parameters"];
const MAX_TARGET_PARTS: usize = 32;
const LOOPS: [&str; 2] = ["for_statement", "for_in_clause"];

fn held_by(holder: Place) -> Holds {
    match holder.field("type").map(Place::text) {
        Some("bool") => Holds::Truth,
        Some("int" | "float") => Holds::Number,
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
