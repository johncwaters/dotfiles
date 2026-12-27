use super::binding::{Binding, Holds};
use super::number::is_zero_literal;
use super::words;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const RUST_NAMES: [&str; 2] = ["identifier", "field_identifier"];
const NUMBER_TYPES: [&str; 14] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];
const TRUTH_OPERATORS: [&str; 8] = ["==", "!=", "<", "<=", ">", ">=", "&&", "||"];
const NUMBER_LITERALS: [&str; 2] = ["integer_literal", "float_literal"];
const STD_FMT_TRAITS: [&str; 9] = ["Display", "Debug", "Binary", "Octal", "LowerHex", "UpperHex", "LowerExp", "UpperExp", "Pointer"];
const STD_FMT_PREFIXES: [&str; 4] = ["fmt", "std::fmt", "core::fmt", "alloc::fmt"];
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

fn is_constant_zero(holder: Place) -> bool {
    let is_constant = holder.kind() == "const_item" || (holder.kind() == "static_item" && !holder.children().any(|child| child.kind() == "mutable_specifier"));
    is_constant && holder.field("value").is_some_and(|value| is_zero_literal(value.text()))
}

fn held_by(holder: Place) -> Holds {
    if is_constant_zero(holder) {
        return Holds::Anything;
    }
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

fn is_std_fmt_trait(trait_text: &str) -> bool {
    let without_generics = trait_text.split('<').next().unwrap_or(trait_text).trim();
    let cleaned = without_generics.strip_prefix("::").unwrap_or(without_generics);
    match cleaned.rsplit_once("::") {
        Some((prefix, name)) => STD_FMT_PREFIXES.contains(&prefix) && STD_FMT_TRAITS.contains(&name),
        None => STD_FMT_TRAITS.contains(&cleaned),
    }
}

fn is_std_fmt_formatter(name: Place, holder: Place) -> bool {
    if name.text() != "f" || holder.kind() != "parameter" {
        return false;
    }
    let Some(function) = holder.parent().filter(|node| node.kind() == "parameters").and_then(Place::parent).filter(|node| node.kind() == "function_item") else {
        return false;
    };
    if function.field("name").map(Place::text) != Some("fmt") {
        return false;
    }
    function.parent().and_then(Place::parent).filter(|owner| owner.kind() == "impl_item").and_then(|owner| owner.field("trait")).is_some_and(|trait_node| is_std_fmt_trait(trait_node.text()))
}

fn is_data_bool_parameter(name: Place, holder: Place, holds: Holds, bool_param_counts: &mut HashMap<usize, usize>) -> bool {
    if holds != Holds::Truth || holder.kind() != "parameter" {
        return false;
    }
    let Some(parameters) = holder.parent().filter(|node| node.kind() == "parameters") else {
        return false;
    };
    let Some(function) = parameters.parent().filter(|node| matches!(node.kind(), "function_item" | "function_signature_item")) else {
        return false;
    };
    let Some(function_name) = function.field("name").map(Place::text) else {
        return false;
    };
    let bool_count = *bool_param_counts.entry(parameters.id()).or_insert_with(|| parameters.children().filter(|child| child.kind() == "parameter" && held_by(*child) == Holds::Truth).take(2).count());
    words::is_bool_data_parameter(function_name, name.text(), bool_count)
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

fn coordinate_container_of(name: Place) -> Option<usize> {
    let holder = name.parent()?;
    if holder.kind() == "field_declaration" && name.is_field("name") {
        return holder.parent().map(Place::id);
    }
    if name.is_field("type") || name.text().starts_with(|letter: char| letter.is_ascii_uppercase()) {
        return None;
    }
    let pattern = std::iter::successors(Some(name), |part| part.parent().filter(|parent| is_pattern_part(*parent))).take(MAX_WRAPPINGS).last()?;
    let owner = pattern.parent().filter(|owner| is_whole_pattern(pattern, *owner))?;
    if matches!(pattern.kind(), "tuple_pattern" | "slice_pattern" | "tuple_struct_pattern") {
        return Some(pattern.id());
    }
    match owner.kind() {
        "parameter" | "let_declaration" => owner.parent().map(Place::id),
        "closure_parameters" => Some(owner.id()),
        _ => None,
    }
}

fn collect_coordinate_containers(tree: &SyntaxTree<'_>) -> HashSet<usize> {
    let mut masks: HashMap<usize, u8> = HashMap::new();
    for place in tree.places() {
        if !RUST_NAMES.contains(&place.kind()) {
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

fn is_coordinate(name: Place, coordinate_containers: &HashSet<usize>) -> bool {
    matches!(name.text(), "x" | "y" | "z") && coordinate_container_of(name).is_some_and(|container| coordinate_containers.contains(&container))
}

fn bound<'source>(name: Place<'source>, coordinate_containers: &HashSet<usize>, bool_param_counts: &mut HashMap<usize, usize>) -> Option<Binding<'source>> {
    if name.kind() == "field_identifier" || name.is_field("type") || name.text().starts_with(|letter: char| letter.is_ascii_uppercase()) {
        return None;
    }
    let pattern = std::iter::successors(Some(name), |part| part.parent().filter(|parent| is_pattern_part(*parent))).take(MAX_WRAPPINGS).last()?;
    let holder = pattern.parent().filter(|holder| is_whole_pattern(pattern, *holder))?;
    if is_std_fmt_formatter(name, holder) {
        return None;
    }
    let holds = if unwrap_mut_ref(pattern) == name { held_by(holder) } else { tuple_element_holds(name, pattern, holder) };
    let is_data_bool = is_data_bool_parameter(name, holder, holds, bool_param_counts);
    Some(Binding::of(name.text()).holding(holds).counting(holder.kind() == "for_expression").with_coordinate(is_coordinate(name, coordinate_containers)).with_data_bool(is_data_bool))
}

fn assigned_truth<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !name.is_field("left") {
        return None;
    }
    let holds = holder.field("right").map_or(Holds::Anything, held_as_written);
    (holds == Holds::Truth).then(|| Binding::of(name.text()).holding(holds))
}

fn binding_at<'source>(name: Place<'source>, coordinate_containers: &HashSet<usize>, bool_param_counts: &mut HashMap<usize, usize>) -> Option<Binding<'source>> {
    let holder = name.parent()?;
    match holder.kind() {
        "function_item" | "function_signature_item" | "const_item" | "static_item" => item(name, holder),
        "field_declaration" if name.is_field("name") => Some(Binding::of(name.text()).holding(held_by(holder)).with_coordinate(is_coordinate(name, coordinate_containers))),
        "assignment_expression" => assigned_truth(name, holder),
        _ => bound(name, coordinate_containers, bool_param_counts),
    }
}

pub fn offsets_in<'tree>(tree: &'tree SyntaxTree<'tree>, is_refused: fn(&Binding<'tree>) -> bool) -> Vec<usize> {
    let coordinate_containers = collect_coordinate_containers(tree);
    let mut bool_param_counts = HashMap::new();
    tree.places()
        .filter(|place| RUST_NAMES.contains(&place.kind()) && binding_at(*place, &coordinate_containers, &mut bool_param_counts).is_some_and(|known| is_refused(&known)))
        .map(Place::start)
        .collect()
}
