use super::binding::{Binding, Holds};
use super::number::is_plain_number;
use crate::source::syntax::Place;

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

fn held_by(holder: Place) -> Holds {
    if let Some(annotation) = holder.field("type") {
        return match annotation.text().trim_start_matches(':').trim() {
            "boolean" => Holds::Truth,
            "number" => Holds::Number,
            _ => Holds::Anything,
        };
    }
    match holder.field("value") {
        Some(value) if is_truth(value) => Holds::Truth,
        Some(value) if is_plain_number(value.text()) => Holds::Number,
        _ => Holds::Anything,
    }
}

fn is_counting(declaration: Place) -> bool {
    declaration.is_field("initializer") && declaration.first_child().is_some_and(|keyword| keyword.kind() != "const")
}

fn declared<'source>(name: Place<'source>, declarator: Place<'source>) -> Option<Binding<'source>> {
    let declaration = declarator.parent()?;
    let is_exported = declaration.parent().is_some_and(|parent| parent.kind() == "export_statement");
    let is_a_truth_literal = declarator.field("value").is_some_and(|value| TRUTH_LITERALS.contains(&value.kind()));
    let holds = match held_by(declarator) {
        Holds::Truth if is_exported && is_a_truth_literal => Holds::Anything,
        Holds::Number if is_exported && NAMES_A_FRAMEWORK_READS.contains(&name.text()) => Holds::Anything,
        written => written,
    };
    Some(Binding::of(name.text()).holding(holds).counting(is_counting(declaration)))
}

fn is_test_context(name: &str, handler: Place) -> bool {
    let is_test_call = |call: Place| call.kind() == "call_expression" && call.field("function").is_some_and(|callee| TEST_CALLS.contains(&callee.text()));
    let is_later_argument = || handler.kind() == "arrow_function" && handler.parent().is_some_and(|arguments| arguments.kind() == "arguments" && arguments.parent().is_some_and(is_test_call));
    name == "t" && is_later_argument() && handler.previous_sibling().is_some_and(|sibling| sibling.kind() == ",")
}

fn taken<'source>(name: Place<'source>, parameter: Place<'source>) -> Option<Binding<'source>> {
    let parameters = parameter.parent()?;
    let owner = parameters.parent()?;
    let is_alone = parameters.children().filter(|child| child.is_named()).nth(1).is_none();
    if SIGNATURES_WITHOUT_BODY.contains(&owner.kind()) || (is_alone && is_test_context(name.text(), owner)) {
        return None;
    }
    let holds = if TYPES_THAT_DICTATE.contains(&owner.kind()) { Holds::Anything } else { held_by(parameter) };
    Some(Binding::of(name.text()).holding(holds))
}

fn walked<'source>(name: Place<'source>, for_loop: Place<'source>) -> Option<Binding<'source>> {
    let keyword = for_loop.field("kind")?;
    Some(Binding::of(name.text()).counting(keyword.kind() != "const"))
}

fn has_a_base_class(member: Place) -> bool {
    let class = member.parent().and_then(Place::parent);
    class.is_some_and(|owner| owner.children().any(|part| part.kind() == "class_heritage"))
}

fn member<'source>(name: Place<'source>, holder: Place<'source>) -> Option<Binding<'source>> {
    let is_in_an_object = holder.parent().is_some_and(|owner| owner.kind() == "object");
    if is_in_an_object || holder.children().any(|part| part.kind() == "override_modifier") {
        return None;
    }
    let is_a_plain_number = holder.field("value").is_some_and(|value| is_plain_number(value.text()));
    let holds = if is_a_plain_number && !has_a_base_class(holder) { Holds::Number } else { Holds::Anything };
    Some(Binding::of(name.text()).holding(holds))
}

pub fn binding_at(name: Place) -> Option<Binding> {
    let holder = name.parent()?;
    let named = Binding::of(name.text());
    match holder.kind() {
        "variable_declarator" if name.is_field("name") => declared(name, holder),
        "required_parameter" | "optional_parameter" if name.is_field("pattern") => taken(name, holder),
        "rest_pattern" => holder.parent().filter(|parameter| parameter.kind() == "required_parameter").and_then(|parameter| taken(name, parameter)),
        "arrow_function" if name.is_field("parameter") => (!is_test_context(name.text(), holder)).then_some(named),
        "catch_clause" if name.is_field("parameter") => Some(named),
        "for_in_statement" if name.is_field("left") => walked(name, holder),
        "method_definition" | "public_field_definition" if name.is_field("name") => member(name, holder),
        kind if NAMED_FUNCTIONS.contains(&kind) && name.is_field("name") => Some(named),
        _ => None,
    }
}
