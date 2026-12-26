use super::clock_loops::clock_loops_in;
use super::lengths::{constant_names_in, is_fixed_length};
use super::other_trees::{ZERO_VALUE, is_nonzero_literal};
use super::renamed_names::renamed_names_in;
use super::syntax::syntax_of;
use crate::call_target::rust::RustTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::{Go, Rust};
use crate::pattern::Pattern;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashSet};

static GO_LOCAL_DURATION: Pattern = Pattern::new(r"\b(\w+)\s*:=\s*([^;\n]{1,120})|\bvar\s+(\w+)(?:\s+[\w.]+)?\s*=\s*([^;\n]{1,120})");

fn rust_constants(tree: &SyntaxTree) -> HashSet<String> {
    let mut names: HashSet<String> = constant_names_in(tree.text).into_iter().map(str::to_owned).collect();
    for place in tree.places().filter(|place| matches!(place.kind(), "let_declaration" | "const_item" | "static_item")) {
        let bound = place.field("pattern").or_else(|| place.field("name"));
        if let (Some(name), Some(value)) = (bound, place.field("value"))
            && name.kind() == "identifier"
            && is_nonzero_literal(value.text())
        {
            names.insert(name.text().to_owned());
        }
    }
    names
}

fn is_rust_timer_call(call: &ResolvedCall<'_>) -> Option<bool> {
    if matches!(call.target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
        return None;
    }
    let segments = call.target.full_segments();
    let (&last, prefix) = segments.split_last()?;
    if matches!(last, "interval" | "interval_at") && (prefix.contains(&"time") || call.arguments.is_some_and(|list| list.text().contains("Duration::"))) {
        return Some(true);
    }
    if matches!(last, "sleep" | "sleep_ms" | "sleep_until" | "park_timeout" | "park_timeout_ms") {
        return Some(false);
    }
    (last == "after" && prefix.last().copied() == Some("Timer")).then_some(false)
}

fn rust_call_name(call: Place<'_>) -> Option<&str> {
    let func = call.field("function")?;
    let target = if func.kind() == "generic_function" { func.field("function")? } else { func };
    Some(target.text())
}

fn is_fresh_rust_wait(callee: Place<'_>) -> bool {
    let method = callee.field("field").map(Place::text).unwrap_or_default();
    let Some(receiver) = callee.field("value") else {
        return false;
    };
    if method == "recv_timeout" && receiver.kind() == "field_expression" {
        let field = receiver.field("field").map(Place::text).unwrap_or_default();
        let source = receiver.field("value").filter(|node| node.kind() == "call_expression");
        return field == "1" && source.and_then(rust_call_name).is_some_and(|name| name.ends_with("channel"));
    }
    if method == "wait_timeout" && receiver.kind() == "call_expression" {
        return rust_call_name(receiver).is_some_and(|name| name == "Condvar::new" || name.ends_with("::Condvar::new"));
    }
    false
}

fn record_unused_rust_receiver(place: Place<'_>, unused_receivers: &mut HashSet<String>) {
    let Some(value) = place.field("value").filter(|node| node.kind() == "call_expression") else {
        return;
    };
    if !rust_call_name(value).is_some_and(|name| name.ends_with("channel")) {
        return;
    }
    let Some(pattern) = place.field("pattern").filter(|node| node.kind() == "tuple_pattern") else {
        return;
    };
    let parts: Vec<Place> = pattern.children().filter(|child| child.is_named()).collect();
    if parts.len() == 2 && parts[0].text().starts_with('_') {
        unused_receivers.insert(parts[1].text().to_owned());
    }
}

fn unsignallable_rust_waits(tree: &SyntaxTree) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut unused_receivers = HashSet::new();
    for place in tree.places() {
        if place.kind() == "let_declaration" {
            record_unused_rust_receiver(place, &mut unused_receivers);
        }
        if place.kind() != "call_expression" {
            continue;
        }
        let Some(callee) = place.field("function").filter(|node| node.kind() == "field_expression") else {
            continue;
        };
        if is_fresh_rust_wait(callee) {
            offsets.push(place.start());
            continue;
        }
        let receiver = callee.field("value").map(Place::text).unwrap_or_default();
        let method = callee.field("field").map(Place::text).unwrap_or_default();
        if method == "recv_timeout" && unused_receivers.contains(receiver) {
            offsets.push(place.start());
        }
    }
    offsets
}

pub fn rust_timers_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Rust);
    let targets = RustTargets::of(tree);
    let names = rust_constants(tree);
    let name_refs: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        let Some(always_refused) = is_rust_timer_call(call) else {
            continue;
        };
        if always_refused || call.is_callback {
            offsets.insert(call.call_start);
            continue;
        }
        let first_argument = call.arguments.and_then(|list| list.children().find(|child| child.is_named())).map(Place::text).unwrap_or_default();
        if !first_argument.is_empty() && !ZERO_VALUE.matches(first_argument.trim()) && is_fixed_length(first_argument, &name_refs) {
            offsets.insert(call.call_start);
        }
    }
    offsets.extend(unsignallable_rust_waits(tree));
    if let Some(syntax) = syntax_of(Rust) {
        offsets.extend(clock_loops_in(&masked, syntax));
    }
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}

fn is_single_case_timer_select(place: Place<'_>, constants: &HashSet<&str>) -> bool {
    let cases: Vec<Place> = place.children().filter(|child| matches!(child.kind(), "communication_case" | "default_case")).collect();
    if cases.len() != 1 || cases[0].kind() != "communication_case" {
        return false;
    }
    let text = cases[0].field("communication").map(Place::text).unwrap_or_default();
    let Some(rest) = text.split_once("time.After(").or_else(|| text.split_once("time.NewTimer(")).map(|(_, after)| after) else {
        return false;
    };
    let Some(argument) = rest.split(')').next() else {
        return false;
    };
    !argument.trim().is_empty() && !ZERO_VALUE.matches(argument.trim()) && is_fixed_length(argument, constants)
}

pub fn go_timers_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Go);
    let Some(syntax) = syntax_of(Go) else {
        return Vec::new();
    };
    let mut constants: HashSet<&str> = constant_names_in(&masked.code);
    for capture in GO_LOCAL_DURATION.captures_in(&masked.code) {
        let (name, assigned) = if !capture.group(1).is_empty() { (capture.group(1), capture.group(2)) } else { (capture.group(3), capture.group(4)) };
        if assigned.bytes().any(|byte| byte.is_ascii_digit()) && is_fixed_length(assigned, &constants) {
            constants.insert(name);
        }
    }
    let mut offsets: BTreeSet<usize> = super::starts_of_timers_with(&masked.code, syntax, &constants).into_iter().collect();
    for place in tree.places().filter(|place| place.kind() == "select_statement") {
        if is_single_case_timer_select(place, &constants) {
            offsets.insert(place.start());
        }
    }
    offsets.extend(clock_loops_in(&masked, syntax));
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
