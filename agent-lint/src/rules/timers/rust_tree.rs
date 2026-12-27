use super::clock_loops::clock_loops_in;
use super::lengths::{is_fixed_length, is_zero_length};
use super::renamed_names::renamed_names_in;
use super::scopes::{SameScope, ScopedBindings, compact_duration_text, is_nonzero_literal, is_noop_aug_assign, is_noop_self_assign, text_mentions_ident};
use super::syntax::syntax_of;
use crate::call_target::rust::RustTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::Rust;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

const MAX_RHS_SCAN_BYTES: usize = 120;
const RUST_TIMER_PREFIXES: [&str; 16] =
    ["std", "core", "thread", "tokio", "time", "async_std", "task", "smol", "futures_timer", "async_io", "glommio", "monoio", "compio", "embassy_time", "spin_sleep", "timer"];

fn rust_binding_identifier(pattern: Place<'_>) -> Option<&str> {
    if pattern.kind() == "identifier" {
        return Some(pattern.text());
    }
    (pattern.kind() == "mut_pattern").then(|| pattern.children().find(|child| child.kind() == "identifier").map(Place::text)).flatten()
}

fn push_non_constant_pattern(pattern: Place<'_>, scope: Range<usize>, bindings: &mut ScopedBindings) {
    for node in pattern.within().filter(|node| node.kind() == "identifier") {
        bindings.push(scope.clone(), node.text().to_owned(), false);
    }
}

fn is_function_item_parameter(place: Place<'_>) -> bool {
    place.parent().filter(|parent| parent.kind() == "parameters").and_then(Place::parent).is_some_and(|owner| owner.kind() == "function_item")
}

fn record_rust_parameters(place: Place<'_>, scope: Range<usize>, bindings: &mut ScopedBindings) {
    if place.kind() == "parameter"
        && is_function_item_parameter(place)
        && let Some(pattern) = place.field("pattern")
    {
        push_non_constant_pattern(pattern, scope, bindings);
        return;
    }
    if place.kind() != "closure_parameters" {
        return;
    }
    for child in place.children().filter(|child| child.is_named()) {
        let pattern = if child.kind() == "parameter" { child.field("pattern") } else { Some(child) };
        if let Some(bound) = pattern {
            push_non_constant_pattern(bound, scope.clone(), bindings);
        }
    }
}

fn rust_constants(tree: &SyntaxTree) -> ScopedBindings {
    let mut bindings = ScopedBindings::from_file_constants(tree.text);
    let mut invalidations: Vec<(String, usize)> = Vec::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        if matches!(place.kind(), "let_declaration" | "const_item" | "static_item")
            && let (Some(bound), Some(value)) = (place.field("pattern").or_else(|| place.field("name")), place.field("value"))
            && let Some(name) = rust_binding_identifier(bound)
        {
            let is_const = compact_duration_text(value).is_some_and(|text| is_nonzero_literal(&text));
            let declared_at = if place.kind() == "let_declaration" { place.start() } else { current_scope.start };
            bindings.push_at(current_scope.clone(), declared_at, name.to_owned(), is_const);
        }
        record_rust_parameters(place, current_scope, &mut bindings);
        if place.kind() == "compound_assignment_expr"
            && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
            && !compact_duration_text(right).is_some_and(|text| is_noop_aug_assign(place.operator().unwrap_or_default(), &text))
        {
            invalidations.push((left.text().to_owned(), place.start()));
        }
        if place.kind() == "assignment_expression"
            && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
            && (right.text().len() > MAX_RHS_SCAN_BYTES || (!is_noop_self_assign(left.text(), right.text()) && (!is_nonzero_literal(right.text()) || text_mentions_ident(right.text(), left.text()))))
        {
            invalidations.push((left.text().to_owned(), place.start()));
        }
        if place.kind() == "for_expression"
            && let Some(pattern) = place.field("pattern")
        {
            push_non_constant_pattern(pattern, place.range(), &mut bindings);
        }
        if matches!(place.kind(), "block" | "function_item" | "closure_expression" | "source_file") {
            scopes.push(place.range());
        }
    }
    for (name, offset) in invalidations {
        bindings.invalidate_innermost(&name, offset);
    }
    bindings
}

fn is_local_rust_prefix(prefix: &[&str]) -> bool {
    prefix.first().is_some_and(|first| matches!(*first, "crate" | "super" | "self" | "Self"))
}

fn is_rust_timer_call(call: &ResolvedCall<'_>) -> Option<bool> {
    if matches!(call.target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
        return None;
    }
    let segments = call.target.full_segments();
    let (&last, prefix) = segments.split_last()?;
    if is_local_rust_prefix(prefix) {
        return None;
    }
    if matches!(last, "interval" | "interval_at") && (prefix.contains(&"time") || (prefix.is_empty() && call.arguments.is_some_and(|list| list.text().contains("Duration::")))) {
        return Some(true);
    }
    if matches!(last, "sleep" | "sleep_ms" | "sleep_until") && (prefix.is_empty() || prefix.iter().any(|segment| RUST_TIMER_PREFIXES.contains(segment))) {
        return Some(false);
    }
    if matches!(last, "park_timeout" | "park_timeout_ms") && (prefix.is_empty() || prefix.iter().any(|segment| matches!(*segment, "std" | "thread"))) {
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
    let bindings = rust_constants(tree);
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        let Some(always_refused) = is_rust_timer_call(call) else {
            continue;
        };
        if always_refused || call.is_callback {
            offsets.insert(call.call_start);
            continue;
        }
        let Some(first_argument) = call.arguments.and_then(|list| list.children().find(|child| child.is_named())).and_then(compact_duration_text) else {
            continue;
        };
        if !first_argument.is_empty() && !is_zero_length(&first_argument) {
            let active_names = bindings.active_names_at(call.call_start, SameScope::Latest);
            if is_fixed_length(&first_argument, &active_names) {
                offsets.insert(call.call_start);
            }
        }
    }
    offsets.extend(unsignallable_rust_waits(tree));
    if let Some(syntax) = syntax_of(Rust) {
        offsets.extend(clock_loops_in(&masked, syntax));
    }
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
