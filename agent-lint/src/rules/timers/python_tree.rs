use super::clock_loops::clock_loops_in;
use super::lengths::is_fixed_length;
use super::renamed_names::renamed_names_in;
use super::scopes::{MAX_DURATION_TEXT_BYTES, PY_TIMEDELTA, SameScope, ScopedBindings, WORD_IDENT, ZERO_VALUE, compact_duration_text, is_nonzero_literal, is_noop_aug_assign, is_noop_self_assign};
use super::syntax::syntax_of;
use crate::call_target::python::PythonTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::Python;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

fn record_python_dict_constants(owner: &str, dictionary: Place<'_>, members: &mut HashSet<String>) {
    for pair in dictionary.children().filter(|child| child.kind() == "pair") {
        let (Some(key), Some(value)) = (pair.field("key"), pair.field("value")) else {
            continue;
        };
        if is_nonzero_literal(value.text()) {
            members.insert(format!("{owner}[{}]", key.text()));
        }
    }
}

fn python_is_mutation(place: Place<'_>) -> Option<(String, usize)> {
    if place.kind() == "augmented_assignment"
        && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
    {
        let operator = place.operator().unwrap_or_default();
        let is_noop = compact_duration_text(right).is_some_and(|text| is_noop_aug_assign(operator, &text));
        return (!is_noop).then(|| (left.text().to_owned(), place.start()));
    }
    if place.kind() == "assignment"
        && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
        && right.text().len() <= 160
        && right.within().any(|node| node.kind() == "identifier" && node.text() == left.text())
    {
        return (!is_noop_self_assign(left.text(), right.text())).then(|| (left.text().to_owned(), place.start()));
    }
    None
}

fn record_python_assignment(place: Place<'_>, scope: Range<usize>, bindings: &mut ScopedBindings, members: &mut HashSet<String>, invalidations: &mut Vec<(String, usize)>) {
    let (Some(left), Some(right)) = (place.field("left"), place.field("right")) else {
        return;
    };
    if left.kind() != "identifier" {
        return;
    }
    if right.kind() == "dictionary" {
        record_python_dict_constants(left.text(), right, members);
        return;
    }
    let Some(right_text) = compact_duration_text(right) else {
        invalidations.push((left.text().to_owned(), place.start()));
        return;
    };
    if is_noop_self_assign(left.text(), &right_text) {
        return;
    }
    let known = bindings.active_names_in_text(&right_text, &WORD_IDENT, place.start(), SameScope::Conservative);
    if is_nonzero_literal(&right_text) || is_fixed_length(&right_text, &known) {
        bindings.push(scope, left.text().to_owned(), true);
        return;
    }
    invalidations.push((left.text().to_owned(), place.start()));
}

struct PythonConstants {
    bindings: ScopedBindings,
    members: HashSet<String>,
}

fn record_python_params(function: Place<'_>, bindings: &mut ScopedBindings) {
    let Some(params) = function.field("parameters") else {
        return;
    };
    let scope = function.range();
    for param in params.children().filter(|child| child.is_named()) {
        match param.kind() {
            "default_parameter" | "typed_default_parameter" => {
                if let (Some(name), Some(value)) = (param.field("name"), param.field("value")) {
                    bindings.push(scope.clone(), name.text().to_owned(), is_nonzero_literal(value.text()));
                }
            }
            "identifier" => bindings.push(scope.clone(), param.text().to_owned(), false),
            "typed_parameter" => {
                if let Some(name) = param.children().find(|child| child.kind() == "identifier") {
                    bindings.push(scope.clone(), name.text().to_owned(), false);
                }
            }
            _ => {}
        }
    }
}

fn python_constants(tree: &SyntaxTree) -> PythonConstants {
    let mut bindings = ScopedBindings::default();
    let mut members = HashSet::new();
    let mut invalidations: Vec<(String, usize)> = Vec::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        if let Some(mutation) = python_is_mutation(place) {
            invalidations.push(mutation);
            continue;
        }
        if place.kind() == "assignment" {
            let scope = scopes.last().cloned().unwrap_or_else(|| place.range());
            record_python_assignment(place, scope, &mut bindings, &mut members, &mut invalidations);
        }
        if place.kind() == "function_definition" {
            record_python_params(place, &mut bindings);
        }
        if matches!(place.kind(), "module" | "function_definition") {
            scopes.push(place.range());
        }
    }
    for (name, offset) in invalidations {
        bindings.invalidate_innermost(&name, offset);
    }
    PythonConstants { bindings, members }
}

fn is_python_timer_call(target: &Target) -> Option<bool> {
    if matches!(target, Target::OwnMethod { .. }) {
        return None;
    }
    match target {
        Target::Imported { module, path } => {
            let name = path.last().map(String::as_str).unwrap_or_default();
            if module == "threading" && name == "Timer" {
                return Some(true);
            }
            if matches!(module.as_str(), "time" | "asyncio" | "trio" | "anyio") && name == "sleep" {
                return Some(false);
            }
            matches!(name, "call_later" | "call_at").then_some(true)
        }
        Target::Global(path) => match path.as_slice() {
            [name] if name == "sleep" => Some(false),
            [_, method] if matches!(method.as_str(), "call_later" | "call_at") => Some(true),
            [module, name] if module == "threading" && name == "Timer" => Some(true),
            [module, name] if matches!(module.as_str(), "time" | "asyncio" | "trio" | "anyio") && name == "sleep" => Some(false),
            _ => None,
        },
        Target::LocalFunction { .. } | Target::OwnMethod { .. } => None,
    }
}

fn is_fixed_python_sleep_argument(argument_text: &str, names: &HashSet<&str>, members: &HashSet<String>) -> bool {
    let trimmed = argument_text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DURATION_TEXT_BYTES || ZERO_VALUE.matches(trimmed) {
        return false;
    }
    if members.contains(trimmed) || PY_TIMEDELTA.matches(trimmed) {
        return true;
    }
    if let Some(prefix) = trimmed.strip_suffix(".total_seconds()") {
        return names.contains(prefix.trim()) || PY_TIMEDELTA.matches(prefix);
    }
    is_fixed_length(trimmed, names)
}

fn is_empty_select_sleep(call: Place<'_>, name_refs: &HashSet<&str>) -> bool {
    let arguments: Vec<Place> = call.field("arguments").map(|list| list.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
    arguments.len() == 4 && arguments[..3].iter().all(|entry| entry.text().trim() == "[]") && is_fixed_python_sleep_argument(arguments[3].text(), name_refs, &HashSet::new())
}

fn is_fresh_python_wait(callee: Place<'_>) -> bool {
    let attribute = callee.field("attribute").map(Place::text).unwrap_or_default();
    let Some(object) = callee.field("object").filter(|node| node.kind() == "call") else {
        return false;
    };
    let Some(constructor) = object.field("function").map(Place::text) else {
        return false;
    };
    match attribute {
        "wait" => matches!(constructor, "Event" | "threading.Event" | "asyncio.Event" | "threading.Condition"),
        "get" => constructor == "queue.Queue",
        _ => false,
    }
}

fn inspect_python_wait_call(place: Place<'_>, name_refs: &HashSet<&str>, set_events: &mut HashSet<String>, offsets: &mut Vec<usize>) {
    let Some(callee) = place.field("function").filter(|node| node.kind() == "attribute") else {
        return;
    };
    if is_fresh_python_wait(callee) {
        offsets.push(place.start());
        return;
    }
    let receiver = callee.field("object").map(Place::text).unwrap_or_default();
    let attribute = callee.field("attribute").map(Place::text).unwrap_or_default();
    if matches!(attribute, "set" | "put" | "put_nowait" | "notify" | "notify_all") {
        set_events.insert(receiver.to_owned());
    }
    if attribute == "select" && is_empty_select_sleep(place, name_refs) {
        offsets.push(place.start());
    }
}

fn record_local_event(place: Place<'_>, local_events: &mut HashSet<String>) {
    let Some((left, right)) = place.field("left").filter(|node| node.kind() == "identifier").zip(place.field("right").filter(|node| node.kind() == "call")) else {
        return;
    };
    if right.field("function").is_some_and(|func| func.text().ends_with("Event") || func.text().ends_with("Queue")) {
        local_events.insert(left.text().to_owned());
    }
}

fn sleep_argument_node<'a>(call: &ResolvedCall<'a>) -> Option<Place<'a>> {
    let first = call.arguments?.children().find(|child| child.is_named())?;
    if first.kind() == "keyword_argument" {
        return first.field("value");
    }
    Some(first)
}

fn is_escaped_local_event_use(place: Place<'_>) -> bool {
    let Some(parent) = place.parent() else {
        return false;
    };
    if parent.kind() == "assignment" && place.is_field("left") {
        return false;
    }
    if parent.kind() == "attribute"
        && place.is_field("object")
        && parent.field("attribute").is_some_and(|attr| matches!(attr.text(), "wait" | "get"))
        && parent.parent().is_some_and(|outer| outer.kind() == "call" && parent.is_field("function"))
    {
        return false;
    }
    true
}

fn has_nonzero_wait_timeout(place: Place<'_>, attribute: &str, name_refs: &HashSet<&str>) -> bool {
    let Some(arguments) = place.field("arguments") else {
        return false;
    };
    let mut positional = Vec::new();
    for child in arguments.children().filter(|child| child.is_named()) {
        if child.kind() == "keyword_argument" {
            if child.field("name").is_some_and(|name| name.text() == "timeout") {
                let value = child.field("value").map(Place::text).unwrap_or_default().trim();
                return !matches!(value, "" | "None" | "False") && !ZERO_VALUE.matches(value) && (is_fixed_length(value, name_refs) || value.bytes().any(|byte| byte.is_ascii_alphanumeric()));
            }
            continue;
        }
        positional.push(child.text().trim());
    }
    let timeout_arg = if attribute == "wait" { positional.first().copied() } else { positional.get(1).copied() };
    timeout_arg.is_some_and(|value| !matches!(value, "" | "None" | "False") && !ZERO_VALUE.matches(value))
}

fn unsignallable_python_waits(tree: &SyntaxTree, names: &HashSet<String>) -> Vec<usize> {
    let mut offsets = Vec::new();
    let name_refs: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut local_events: HashSet<String> = HashSet::new();
    let mut set_events: HashSet<String> = HashSet::new();
    let mut escaped_events: HashSet<String> = HashSet::new();
    for place in tree.places() {
        if place.kind() == "assignment" {
            record_local_event(place, &mut local_events);
        }
        if place.kind() == "call" {
            inspect_python_wait_call(place, &name_refs, &mut set_events, &mut offsets);
        }
        if place.kind() == "identifier" && local_events.contains(place.text()) && is_escaped_local_event_use(place) {
            escaped_events.insert(place.text().to_owned());
        }
    }
    for place in tree.places().filter(|place| place.kind() == "call") {
        let Some(callee) = place.field("function").filter(|node| node.kind() == "attribute") else {
            continue;
        };
        let receiver = callee.field("object").map(Place::text).unwrap_or_default();
        let attribute = callee.field("attribute").map(Place::text).unwrap_or_default();
        let is_trapped = local_events.contains(receiver) && !set_events.contains(receiver) && !escaped_events.contains(receiver);
        if is_trapped && matches!(attribute, "wait" | "get") && has_nonzero_wait_timeout(place, attribute, &name_refs) {
            offsets.push(place.start());
        }
    }
    offsets
}

pub fn python_timers_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Python);
    let targets = PythonTargets::of(tree);
    let constants = python_constants(tree);
    let mut offsets = BTreeSet::new();
    let mut allowed_calls = HashSet::new();
    for call in &targets.calls {
        if !call.is_callback && matches!(call.target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
            allowed_calls.insert(call.call.id());
        }
        let Some(always_refused) = is_python_timer_call(&call.target) else {
            continue;
        };
        if always_refused || call.is_callback {
            offsets.insert(call.call_start);
            continue;
        }
        let Some(first_argument) = sleep_argument_node(call).and_then(compact_duration_text) else {
            continue;
        };
        let active = constants.bindings.active_names_in_text(&first_argument, &WORD_IDENT, call.call_start, SameScope::Conservative);
        if is_fixed_python_sleep_argument(&first_argument, &active, &constants.members) {
            offsets.insert(call.call_start);
        }
    }
    for place in tree.places().filter(|place| place.kind() == "call" && !allowed_calls.contains(&place.id())) {
        let is_loop_timer =
            place.field("function").filter(|callee| callee.kind() == "attribute").and_then(|callee| callee.field("attribute")).is_some_and(|attr| matches!(attr.text(), "call_later" | "call_at"));
        if is_loop_timer {
            offsets.insert(place.start());
        }
    }
    offsets.extend(unsignallable_python_waits(tree, &constants.bindings.all_active_names()));
    if let Some(syntax) = syntax_of(Python) {
        offsets.extend(clock_loops_in(&masked, syntax));
    }
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
