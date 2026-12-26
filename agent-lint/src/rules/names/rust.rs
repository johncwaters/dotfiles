use super::binding::{Binding, Holds};
use crate::source::syntax::Place;

const NUMBER_TYPES: [&str; 14] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];
const TRUTH_OPERATORS: [&str; 8] = ["==", "!=", "<", "<=", ">", ">=", "&&", "||"];
const NUMBER_LITERALS: [&str; 2] = ["integer_literal", "float_literal"];
const MAX_WRAPPINGS: usize = 64;

fn unwrapped(value: Place) -> Option<Place> {
    let is_negation = value.kind() == "unary_expression" && value.first_child().is_some_and(|operator| operator.kind() == "!");
    let is_wrapper = is_negation || value.kind() == "parenthesized_expression";
    is_wrapper.then(|| value.children().find(|child| child.is_named())).flatten()
}

fn held_as_written(value: Place) -> Holds {
    let Some(inner) = std::iter::successors(Some(value), |place| unwrapped(*place)).take(MAX_WRAPPINGS).last() else {
        return Holds::Anything;
    };
    let is_negative_literal = || inner.first_child().is_some_and(|sign| sign.kind() == "-") && inner.children().nth(1).is_some_and(|literal| NUMBER_LITERALS.contains(&literal.kind()));
    match inner.kind() {
        "boolean_literal" => Holds::Truth,
        "binary_expression" if inner.operator().is_some_and(|operator| TRUTH_OPERATORS.contains(&operator)) => Holds::Truth,
        "unary_expression" if is_negative_literal() => Holds::Number,
        kind if NUMBER_LITERALS.contains(&kind) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn held_by(holder: Place) -> Holds {
    match (holder.field("type").map(Place::text), holder.field("value")) {
        (Some("bool"), _) => Holds::Truth,
        (Some(annotation), _) if NUMBER_TYPES.contains(&annotation) => Holds::Number,
        (None, Some(value)) if holder.kind() == "let_declaration" => held_as_written(value),
        _ => Holds::Anything,
    }
}

fn is_dictated_by_a_trait(item: Place) -> bool {
    item.parent().and_then(Place::parent).is_some_and(|owner| owner.kind() == "impl_item" && owner.field("trait").is_some())
}

fn item<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    let is_the_name = name.is_field("name") && !is_dictated_by_a_trait(holder);
    is_the_name.then(|| Binding::of(name.text()).holding(held_by(holder)))
}

fn is_pattern_part(place: Place) -> bool {
    place.kind().ends_with("_pattern") && place.kind() != "match_pattern"
}

fn is_whole_pattern(pattern: Place, holder: Place) -> bool {
    match holder.kind() {
        "let_declaration" | "parameter" | "for_expression" | "let_condition" => pattern.is_field("pattern"),
        "match_pattern" => holder.first_child() == Some(pattern),
        "closure_parameters" => true,
        _ => false,
    }
}

fn unwrap_mut_ref(pattern: Place) -> Place {
    let mut current = pattern;
    for _ in 0..4 {
        if !matches!(current.kind(), "mut_pattern" | "ref_pattern") {
            break;
        }
        let Some(inner) = current.children().find(|child| child.is_named()) else {
            break;
        };
        current = inner;
    }
    current
}

fn tuple_element_holds(name: Place, pattern: Place, holder: Place) -> Holds {
    if pattern.kind() != "tuple_pattern" {
        return Holds::Anything;
    }
    let Some(tuple_value) = holder.field("value").filter(|value| value.kind() == "tuple_expression") else {
        return Holds::Anything;
    };
    let Some(position) = pattern.children().filter(|child| child.is_named()).position(|child| unwrap_mut_ref(child) == name) else {
        return Holds::Anything;
    };
    tuple_value.children().filter(|child| child.is_named()).nth(position).map_or(Holds::Anything, held_as_written)
}

fn bound<'source>(name: Place<'source>) -> Option<Binding<'source>> {
    if name.is_field("type") || name.text().starts_with(|letter: char| letter.is_ascii_uppercase()) {
        return None;
    }
    let pattern = std::iter::successors(Some(name), |part| part.parent().filter(|parent| is_pattern_part(*parent))).take(MAX_WRAPPINGS).last()?;
    let holder = pattern.parent().filter(|holder| is_whole_pattern(pattern, *holder))?;
    let holds = if unwrap_mut_ref(pattern) == name { held_by(holder) } else { tuple_element_holds(name, pattern, holder) };
    Some(Binding::of(name.text()).holding(holds).counting(holder.kind() == "for_expression"))
}

fn assigned_truth<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !name.is_field("left") {
        return None;
    }
    let holds = holder.field("right").map_or(Holds::Anything, held_as_written);
    (holds == Holds::Truth).then(|| Binding::of(name.text()).holding(holds))
}

pub fn binding_at(name: Place) -> Option<Binding> {
    let holder = name.parent()?;
    match holder.kind() {
        "function_item" | "function_signature_item" | "const_item" | "static_item" => item(name, holder),
        "field_declaration" if name.is_field("name") => Some(Binding::of(name.text()).holding(held_by(holder))),
        "assignment_expression" => assigned_truth(name, holder),
        _ => bound(name),
    }
}
