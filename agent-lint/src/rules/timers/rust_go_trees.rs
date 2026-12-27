use super::clock_loops::clock_loops_in;
use super::go_select::{bounding_timer_offsets_in, is_in_any_range, synctest_ranges_in};
use super::lengths::{constant_names_in, has_duration_literal, has_go_duration_unit, is_fixed_length};
use super::other_trees::{ZERO_VALUE, compact_duration_text, invalidate_innermost_scope, is_nonzero_literal, is_noop_aug_assign, is_noop_self_assign};
use super::renamed_names::renamed_names_in;
use super::syntax::syntax_of;
use crate::call_target::rust::RustTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::{Go, Rust};
use crate::pattern::Pattern;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

const MAX_RHS_SCAN_BYTES: usize = 120;
static WORD_IDENT: Pattern = Pattern::new(r"\b[A-Za-z_]\w*\b");
const RUST_TIMER_PREFIXES: [&str; 16] =
    ["std", "core", "thread", "tokio", "time", "async_std", "task", "smol", "futures_timer", "async_io", "glommio", "monoio", "compio", "embassy_time", "spin_sleep", "timer"];

fn rust_binding_identifier(pattern: Place<'_>) -> Option<&str> {
    if pattern.kind() == "identifier" {
        return Some(pattern.text());
    }
    (pattern.kind() == "mut_pattern").then(|| pattern.children().find(|child| child.kind() == "identifier").map(Place::text)).flatten()
}

fn text_mentions_ident(text: &str, name: &str) -> bool {
    WORD_IDENT.ranges_in(text).into_iter().any(|found| &text[found] == name)
}

fn is_scoped_constant_at(entries: &[(Range<usize>, bool)], offset: usize) -> bool {
    entries
        .iter()
        .enumerate()
        .filter(|(_, (scope, _))| scope.start <= offset && offset < scope.end)
        .min_by_key(|(index, (scope, _))| (scope.end - scope.start, std::cmp::Reverse(*index)))
        .is_some_and(|(_, (_, is_constant))| *is_constant)
}

fn names_active_at(bindings: &HashMap<String, Vec<(Range<usize>, bool)>>, offset: usize) -> HashSet<&str> {
    bindings.iter().filter(|(_, entries)| is_scoped_constant_at(entries, offset)).map(|(name, _)| name.as_str()).collect()
}

fn rust_constants(tree: &SyntaxTree) -> HashMap<String, Vec<(Range<usize>, bool)>> {
    let file_scope = 0..tree.text.len().max(1);
    let mut bindings: HashMap<String, Vec<(Range<usize>, bool)>> = HashMap::new();
    for name in constant_names_in(tree.text) {
        bindings.entry(name.to_owned()).or_default().push((file_scope.clone(), true));
    }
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
            bindings.entry(name.to_owned()).or_default().push((current_scope.clone(), is_const));
        }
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
            && let Some(name) = place.field("pattern").and_then(rust_binding_identifier)
        {
            bindings.entry(name.to_owned()).or_default().push((place.range(), false));
        }
        if matches!(place.kind(), "block" | "function_item" | "closure_expression" | "source_file") {
            scopes.push(place.range());
        }
    }
    for (name, offset) in invalidations {
        if let Some(entries) = bindings.get_mut(&name) {
            invalidate_innermost_scope(entries, offset);
        }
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
        if !first_argument.is_empty() && !ZERO_VALUE.matches(first_argument.trim()) {
            let active_names = names_active_at(&bindings, call.call_start);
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

fn has_active_const_ident(text: &str, active: &HashSet<&str>) -> bool {
    WORD_IDENT.ranges_in(text).into_iter().any(|found| active.contains(&text[found]))
}

fn is_go_const_duration(text: &str, active: &HashSet<&str>) -> bool {
    text.len() <= MAX_RHS_SCAN_BYTES && (has_duration_literal(text) || has_active_const_ident(text, active)) && is_fixed_length(text, active)
}

fn record_go_declaration(place: Place<'_>, scope: Range<usize>, bindings: &mut HashMap<String, Vec<(Range<usize>, bool)>>) {
    let (left_nodes, right_nodes): (Vec<Place>, Vec<Place>) = match place.kind() {
        "short_var_declaration" => (
            place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect(),
            place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect(),
        ),
        "var_spec" | "const_spec" => {
            (place.children().filter(|child| child.is_field("name")).collect(), place.field("value").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect())
        }
        _ => return,
    };
    let active = names_active_at(bindings, place.start());
    let active_owned: HashSet<String> = active.into_iter().map(str::to_owned).collect();
    let active_refs: HashSet<&str> = active_owned.iter().map(String::as_str).collect();
    for (index, lhs) in left_nodes.into_iter().enumerate() {
        if lhs.kind() != "identifier" {
            continue;
        }
        let is_const = right_nodes.get(index).is_some_and(|rhs| is_go_const_duration(rhs.text(), &active_refs));
        bindings.entry(lhs.text().to_owned()).or_default().push((scope.clone(), is_const));
    }
}

fn record_go_assignment_mutations(place: Place<'_>, bindings: &HashMap<String, Vec<(Range<usize>, bool)>>, invalidations: &mut Vec<(String, usize)>) {
    let op = place.operator().unwrap_or("=");
    let left_ids: Vec<Place> = place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
    let right_exprs: Vec<Place> = place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
    for (index, lhs) in left_ids.into_iter().enumerate() {
        if lhs.kind() != "identifier" || !bindings.contains_key(lhs.text()) {
            continue;
        }
        let Some(rhs) = right_exprs.get(index) else {
            invalidations.push((lhs.text().to_owned(), place.start()));
            continue;
        };
        let rhs_text = rhs.text();
        if op != "=" {
            if rhs_text.len() > MAX_RHS_SCAN_BYTES || !is_noop_aug_assign(op, rhs_text) {
                invalidations.push((lhs.text().to_owned(), place.start()));
            }
            continue;
        }
        if rhs_text.len() <= MAX_RHS_SCAN_BYTES && is_noop_self_assign(lhs.text(), rhs_text) {
            continue;
        }
        let active = names_active_at(bindings, place.start());
        let is_constant_rhs = rhs_text.len() <= MAX_RHS_SCAN_BYTES && is_go_const_duration(rhs_text, &active) && !text_mentions_ident(rhs_text, lhs.text());
        if !is_constant_rhs {
            invalidations.push((lhs.text().to_owned(), place.start()));
        }
    }
}

fn go_constants(tree: &SyntaxTree, code: &str) -> HashMap<String, Vec<(Range<usize>, bool)>> {
    let file_scope = 0..code.len().max(1);
    let mut bindings: HashMap<String, Vec<(Range<usize>, bool)>> = HashMap::new();
    for name in constant_names_in(code) {
        bindings.entry(name.to_owned()).or_default().push((file_scope.clone(), true));
    }
    let mut invalidations: Vec<(String, usize)> = Vec::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        if matches!(place.kind(), "short_var_declaration" | "var_spec" | "const_spec") {
            record_go_declaration(place, current_scope, &mut bindings);
        }
        if matches!(place.kind(), "inc_statement" | "dec_statement")
            && let Some(target) = place.children().find(|child| child.kind() == "identifier")
            && bindings.contains_key(target.text())
        {
            invalidations.push((target.text().to_owned(), place.start()));
        }
        if place.kind() == "assignment_statement" {
            record_go_assignment_mutations(place, &bindings, &mut invalidations);
        }
        if matches!(place.kind(), "block" | "function_declaration" | "method_declaration" | "func_literal" | "for_statement" | "source_file") {
            scopes.push(place.range());
        }
    }
    for (name, offset) in invalidations {
        if let Some(entries) = bindings.get_mut(&name) {
            invalidate_innermost_scope(entries, offset);
        }
    }
    bindings
}

fn unwrap_go_parens<'tree>(mut node: Place<'tree>) -> Place<'tree> {
    for _ in 0..8 {
        if node.kind() != "parenthesized_expression" {
            break;
        }
        let Some(inner) = node.children().find(|child| child.is_named()) else {
            break;
        };
        node = inner;
    }
    node
}

fn is_go_timer_type(type_text: &str) -> bool {
    let stripped = type_text.trim().trim_start_matches('*').trim();
    matches!(stripped, "time.Timer" | "time.Ticker")
}

fn is_go_timer_call(node: Place<'_>) -> bool {
    let unwrapped = unwrap_go_parens(node);
    if unwrapped.kind() != "call_expression" {
        return false;
    }
    let Some(callee) = unwrapped.field("function").filter(|found| found.kind() == "selector_expression") else {
        return false;
    };
    callee.field("operand").map(Place::text) == Some("time") && matches!(callee.field("field").map(Place::text), Some("NewTimer" | "NewTicker"))
}

fn go_timer_expr_is_timer(node: Place<'_>, timer_bindings: &HashMap<String, Vec<(Range<usize>, bool)>>, offset: usize) -> bool {
    let unwrapped = unwrap_go_parens(node);
    if is_go_timer_call(unwrapped) {
        return true;
    }
    unwrapped.kind() == "identifier" && timer_bindings.get(unwrapped.text()).is_some_and(|entries| is_scoped_constant_at(entries, offset))
}

fn record_go_timer_pairings(place: Place<'_>, scope: Range<usize>, timers: &mut HashMap<String, Vec<(Range<usize>, bool)>>) {
    let (left_nodes, right_nodes): (Vec<Place>, Vec<Place>) = match place.kind() {
        "short_var_declaration" | "assignment_statement" => (
            place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect(),
            place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect(),
        ),
        "var_spec" => {
            let names: Vec<Place> = place.children().filter(|child| child.is_field("name")).collect();
            let values: Vec<Place> = place.field("value").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
            if values.is_empty() && place.field("type").is_some_and(|node| is_go_timer_type(node.text())) {
                for name in names {
                    timers.entry(name.text().to_owned()).or_default().push((scope.clone(), true));
                }
                return;
            }
            (names, values)
        }
        _ => return,
    };
    for (index, lhs) in left_nodes.into_iter().enumerate() {
        if lhs.kind() != "identifier" {
            continue;
        }
        let is_timer = right_nodes.get(index).is_some_and(|rhs| go_timer_expr_is_timer(*rhs, timers, place.start()));
        timers.entry(lhs.text().to_owned()).or_default().push((scope.clone(), is_timer));
    }
}

fn go_timer_bindings(tree: &SyntaxTree<'_>) -> HashMap<String, Vec<(Range<usize>, bool)>> {
    let mut timers: HashMap<String, Vec<(Range<usize>, bool)>> = HashMap::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        if place.kind() == "parameter_declaration" && place.field("type").is_some_and(|node| is_go_timer_type(node.text())) {
            for name in place.children().filter(|child| child.is_field("name") && child.kind() == "identifier") {
                timers.entry(name.text().to_owned()).or_default().push((current_scope.clone(), true));
            }
        }
        if matches!(place.kind(), "short_var_declaration" | "assignment_statement" | "var_spec") {
            record_go_timer_pairings(place, current_scope, &mut timers);
        }
        if matches!(place.kind(), "block" | "function_declaration" | "method_declaration" | "func_literal" | "for_statement" | "source_file") {
            scopes.push(place.range());
        }
    }
    timers
}

fn go_timer_reset_offsets(tree: &SyntaxTree<'_>, bindings: &HashMap<String, Vec<(Range<usize>, bool)>>) -> Vec<usize> {
    let timer_bindings = go_timer_bindings(tree);
    let mut offsets = Vec::new();
    for place in tree.places().filter(|node| node.kind() == "call_expression") {
        let Some(callee) = place.field("function").filter(|node| node.kind() == "selector_expression") else {
            continue;
        };
        if callee.field("field").map(Place::text) != Some("Reset") {
            continue;
        }
        let Some(arguments) = place.field("arguments") else {
            continue;
        };
        let argument_nodes: Vec<Place> = arguments.children().filter(|child| child.is_named()).collect();
        if argument_nodes.len() != 1 {
            continue;
        }
        let length = argument_nodes[0].text().trim();
        if length.is_empty() || length.len() > MAX_RHS_SCAN_BYTES {
            continue;
        }
        let is_timer_receiver = callee.field("operand").is_some_and(|receiver| go_timer_expr_is_timer(receiver, &timer_bindings, place.start()));
        if !is_timer_receiver && !has_go_duration_unit(length) {
            continue;
        }
        let active = names_active_at(bindings, place.start());
        if !ZERO_VALUE.matches(length) && is_go_const_duration(length, &active) {
            offsets.push(place.start());
        }
    }
    offsets
}

pub fn go_timers_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Go);
    let Some(syntax) = syntax_of(Go) else {
        return Vec::new();
    };
    let bindings = go_constants(tree, &masked.code);
    let bounding_timers = bounding_timer_offsets_in(tree);
    let synctest_ranges = synctest_ranges_in(tree);
    let mut offsets: BTreeSet<usize> = super::starts_of_timers_scoped(&masked.code, syntax, |offset| names_active_at(&bindings, offset))
        .into_iter()
        .chain(go_timer_reset_offsets(tree, &bindings))
        .filter(|offset| !bounding_timers.contains(offset))
        .collect();
    for place in tree.places().filter(|place| place.kind() == "select_statement") {
        let active = names_active_at(&bindings, place.start());
        if is_single_case_timer_select(place, &active) {
            offsets.insert(place.start());
        }
    }
    offsets.extend(clock_loops_in(&masked, syntax));
    offsets.retain(|offset| !is_in_any_range(&synctest_ranges, *offset));
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
