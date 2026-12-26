use super::binding::{Binding, Holds};
use super::number::is_plain_number;
use crate::file_kind::FileKind;
use crate::source::syntax::Place;

const PARAMETER_LISTS: [&str; 2] = ["parameters", "lambda_parameters"];
const MAX_TARGET_PARTS: usize = 32;
const CONSTRUCTOR: &str = "__init__";
const LOOPS: [&str; 2] = ["for_statement", "for_in_clause"];
const DESTRUCTURE_PATTERNS: [&str; 4] = ["pattern_list", "tuple_pattern", "list_pattern", "list_splat_pattern"];
const MATCH_PATTERNS: [&str; 6] = ["case_pattern", "union_pattern", "list_pattern", "tuple_pattern", "splat_pattern", "as_pattern"];

fn is_python_truth(value: Place) -> bool {
    let mut pending = vec![value];
    while let Some(current) = pending.pop() {
        match current.kind() {
            "parenthesized_expression" => pending.extend(current.children().find(|child| child.is_named())),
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

fn holds_a_plain_number(holder: Place) -> bool {
    holder.field("right").or(holder.field("value")).is_some_and(|value| is_plain_number(value.text()))
}

fn holds_a_truth(holder: Place) -> bool {
    holder.field("right").or(holder.field("value")).is_some_and(is_python_truth)
}

fn is_all_caps_constant(name: &str) -> bool {
    name.bytes().any(|byte| byte.is_ascii_uppercase()) && name.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_in_a_derived_class(member: Place) -> bool {
    let undecorated = member.parent().filter(|parent| parent.kind() == "decorated_definition").unwrap_or(member);
    let class = undecorated.parent().and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.is_some_and(|owner| owner.field("superclasses").is_some())
}

fn is_in_meta_class(assignment: Place) -> bool {
    let class = assignment.parent().filter(|parent| parent.kind() == "expression_statement").and_then(Place::parent).and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.and_then(|owner| owner.field("name")).is_some_and(|name| name.text() == "Meta")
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

fn held_by(holder: Place, name_text: &str) -> Holds {
    match holder.field("type").map(Place::text) {
        Some("bool") => Holds::Truth,
        Some("int" | "float") if !is_read_by_a_tool(holder) => Holds::Number,
        None if holds_a_truth(holder) && !is_all_caps_constant(name_text) && !is_in_meta_class(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Truth,
        None if holds_a_plain_number(holder) && !is_read_by_a_tool(holder) && !is_named_by_its_caller(holder) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn is_enumerate_counter(name: Place, target: Place, holder: Place) -> bool {
    let Some(right) = holder.field("right").filter(|right| right.kind() == "call") else {
        return false;
    };
    let is_enumerate = right.field("function").is_some_and(|callee| matches!(callee.text(), "enumerate" | "builtins.enumerate"));
    is_enumerate && target.children().find(|child| child.is_named()) == Some(name)
}

fn assigned<'source>(name: Place<'source>, target: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    if !target.is_field("left") {
        return None;
    }
    let is_loop = LOOPS.contains(&holder.kind());
    let is_counter = is_loop && (target == name || is_enumerate_counter(name, target, holder) || target.children().take(MAX_TARGET_PARTS).any(|part| part.kind() == "tuple_pattern"));
    let holds = if target == name { held_by(holder, name.text()) } else { Holds::Anything };
    let named = Binding::of(name.text()).holding(holds).counting(is_counter);
    match holder.kind() {
        "assignment" => Some(Binding { is_bare_field: holder.field("right").is_none(), ..named }),
        kind if LOOPS.contains(&kind) => Some(named),
        _ => None,
    }
}

fn is_parameter(place: Place) -> bool {
    place.parent().is_some_and(|parent| PARAMETER_LISTS.contains(&parent.kind()) || (parent.kind() == "typed_parameter" && !place.is_field("type")))
}

fn climb_destructure<'source>(name: Place<'source>) -> Option<Binding<'source>> {
    let mut current = name;
    for _ in 0..8 {
        let parent = current.parent()?;
        if DESTRUCTURE_PATTERNS.contains(&parent.kind()) {
            current = parent;
            continue;
        }
        if matches!(parent.kind(), "assignment" | "for_statement" | "for_in_clause") {
            return assigned(name, current, parent);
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

fn self_field_assignment<'source>(name: Place<'source>, attribute: Place<'source>) -> Option<Binding<'source>> {
    if !name.is_field("attribute") || !attribute.field("object").is_some_and(|receiver| receiver.text() == "self") {
        return None;
    }
    let assignment = attribute.parent().filter(|parent| parent.kind() == "assignment" && attribute.is_field("left"))?;
    let in_derived = std::iter::successors(assignment.parent(), |outer| outer.parent()).find(|outer| outer.kind() == "class_definition").is_some_and(|class| class.field("superclasses").is_some());
    if in_derived {
        return None;
    }
    Some(Binding::of(name.text()).holding(held_by(assignment, name.text())))
}

pub fn binding_at(name: Place) -> Option<Binding> {
    let holder = name.parent()?;
    let named = Binding::of(name.text());
    match holder.kind() {
        "assignment" | "for_statement" | "for_in_clause" => assigned(name, name, holder),
        "attribute" => self_field_assignment(name, holder),
        kind if DESTRUCTURE_PATTERNS.contains(&kind) => climb_destructure(name).or_else(|| match_capture(name, holder)),
        "typed_parameter" if !name.is_field("type") => Some(named.holding(held_by(holder, name.text()))),
        "typed_default_parameter" | "default_parameter" if name.is_field("name") => Some(named.holding(held_by(holder, name.text()))),
        "list_splat_pattern" | "dictionary_splat_pattern" => is_parameter(holder).then_some(named),
        "parameters" | "lambda_parameters" | "as_pattern_target" => Some(named),
        "function_definition" if name.is_field("name") => Some(named),
        "named_expression" if name.is_field("name") => Some(named.holding(held_by(holder, name.text()))),
        "aliased_import" if name.is_field("alias") => Some(named),
        "dotted_name" | "case_pattern" | "union_pattern" | "splat_pattern" | "as_pattern" | "keyword_pattern" | "class_pattern" => match_capture(name, holder),
        _ => None,
    }
}
