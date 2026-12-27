use super::clock_loops::clock_loops_in;
use super::go_select::{bounding_timer_offsets_in, is_in_any_range, synctest_ranges_in};
use super::lengths::{has_duration_literal, is_fixed_length, is_zero_length};
use super::renamed_names::renamed_names_in;
use super::scopes::{SameScope, ScopedBindings, WORD_IDENT, is_noop_aug_assign, is_noop_self_assign, text_mentions_ident};
use super::syntax::syntax_of;
use crate::language::Language::Go;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

const MAX_RHS_SCAN_BYTES: usize = 120;

fn is_single_case_timer_select(place: Place<'_>, bindings: &ScopedBindings) -> bool {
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
    let active = bindings.active_names_in_text(argument, &WORD_IDENT, place.start(), SameScope::Latest);
    !argument.trim().is_empty() && !is_zero_length(argument) && is_fixed_length(argument, &active)
}

fn has_active_const_ident(text: &str, active: &HashSet<&str>) -> bool {
    WORD_IDENT.ranges_in(text).into_iter().any(|found| active.contains(&text[found]))
}

fn is_go_const_duration(text: &str, active: &HashSet<&str>) -> bool {
    text.len() <= MAX_RHS_SCAN_BYTES && (has_duration_literal(text) || has_active_const_ident(text, active)) && is_fixed_length(text, active)
}

fn record_go_declaration(place: Place<'_>, scope: Range<usize>, is_file_scope: bool, bindings: &mut ScopedBindings) {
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
    let declared_at = if place.kind() == "const_spec" || (place.kind() == "var_spec" && is_file_scope) { scope.start } else { place.start() };
    let is_const_flags: Vec<bool> = left_nodes
        .iter()
        .enumerate()
        .map(|(index, lhs)| {
            if lhs.kind() != "identifier" {
                return false;
            }
            right_nodes.get(index).is_some_and(|rhs| {
                let text = rhs.text();
                let active = bindings.active_names_in_text(text, &WORD_IDENT, place.start(), SameScope::Latest);
                is_go_const_duration(text, &active)
            })
        })
        .collect();
    for (lhs, is_const) in left_nodes.into_iter().zip(is_const_flags) {
        if lhs.kind() == "identifier" {
            bindings.push_at(scope.clone(), declared_at, lhs.text().to_owned(), is_const);
        }
    }
}

fn go_function_parameter_scope(param: Place<'_>) -> Option<Range<usize>> {
    let list = param.parent().filter(|parent| parent.kind() == "parameter_list")?;
    let owner = list.parent().filter(|parent| matches!(parent.kind(), "function_declaration" | "method_declaration" | "func_literal"))?;
    Some(owner.range())
}

fn record_go_assignment_mutations(place: Place<'_>, bindings: &ScopedBindings, invalidations: &mut Vec<(String, usize)>) {
    let operator = place.operator().unwrap_or("=");
    let left_ids: Vec<Place> = place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
    let right_exprs: Vec<Place> = place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
    for (index, lhs) in left_ids.into_iter().enumerate() {
        if lhs.kind() != "identifier" || !bindings.contains(lhs.text()) {
            continue;
        }
        let Some(rhs) = right_exprs.get(index) else {
            invalidations.push((lhs.text().to_owned(), place.start()));
            continue;
        };
        let rhs_text = rhs.text();
        if operator != "=" {
            if rhs_text.len() > MAX_RHS_SCAN_BYTES || !is_noop_aug_assign(operator, rhs_text) {
                invalidations.push((lhs.text().to_owned(), place.start()));
            }
            continue;
        }
        if rhs_text.len() <= MAX_RHS_SCAN_BYTES && is_noop_self_assign(lhs.text(), rhs_text) {
            continue;
        }
        let active = bindings.active_names_in_text(rhs_text, &WORD_IDENT, place.start(), SameScope::Latest);
        let is_constant_rhs = rhs_text.len() <= MAX_RHS_SCAN_BYTES && is_go_const_duration(rhs_text, &active) && !text_mentions_ident(rhs_text, lhs.text());
        if !is_constant_rhs {
            invalidations.push((lhs.text().to_owned(), place.start()));
        }
    }
}

fn record_go_non_const_bindings(place: Place<'_>, current_scope: Range<usize>, bindings: &mut ScopedBindings) {
    if matches!(place.kind(), "parameter_declaration" | "variadic_parameter_declaration")
        && let Some(func_scope) = go_function_parameter_scope(place)
    {
        for name in place.children().filter(|child| child.is_field("name") && child.kind() == "identifier") {
            bindings.push(func_scope.clone(), name.text().to_owned(), false);
        }
        return;
    }
    if place.kind() == "range_clause"
        && let Some(left) = place.field("left")
    {
        for name in left.children().filter(|child| child.kind() == "identifier") {
            bindings.push(current_scope.clone(), name.text().to_owned(), false);
        }
    }
}

fn go_constants(tree: &SyntaxTree, code: &str) -> ScopedBindings {
    let mut bindings = ScopedBindings::from_file_constants(code);
    let mut invalidations: Vec<(String, usize)> = Vec::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        if matches!(place.kind(), "short_var_declaration" | "var_spec" | "const_spec") {
            record_go_declaration(place, current_scope.clone(), scopes.len() <= 1, &mut bindings);
        }
        record_go_non_const_bindings(place, current_scope, &mut bindings);
        if matches!(place.kind(), "inc_statement" | "dec_statement")
            && let Some(target) = place.children().find(|child| child.kind() == "identifier")
            && bindings.contains(target.text())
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
        bindings.invalidate_innermost(&name, offset);
    }
    bindings
}

fn is_go_timer_type(type_text: &str) -> bool {
    let stripped = type_text.trim().trim_start_matches('*').trim();
    matches!(stripped, "time.Timer" | "time.Ticker")
}

fn is_go_timer_call(node: Place<'_>) -> bool {
    let unwrapped = node.without_parens();
    if unwrapped.kind() != "call_expression" {
        return false;
    }
    let Some(callee) = unwrapped.field("function").filter(|found| found.kind() == "selector_expression") else {
        return false;
    };
    callee.field("operand").map(Place::text) == Some("time") && matches!(callee.field("field").map(Place::text), Some("NewTimer" | "NewTicker"))
}

struct GoTimerBindings {
    locals: ScopedBindings,
    fields: HashSet<String>,
}

fn go_timer_expr_is_timer(node: Place<'_>, timer_bindings: &GoTimerBindings, offset: usize) -> bool {
    let unwrapped = node.without_parens();
    if is_go_timer_call(unwrapped) {
        return true;
    }
    if unwrapped.kind() == "identifier" {
        return timer_bindings.locals.is_active_at(unwrapped.text(), offset, SameScope::Latest);
    }
    unwrapped.kind() == "selector_expression" && unwrapped.field("field").is_some_and(|field| timer_bindings.fields.contains(field.text()))
}

fn record_go_timer_pairings(place: Place<'_>, scope: Range<usize>, timers: &mut GoTimerBindings) {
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
                    timers.locals.push(scope.clone(), name.text().to_owned(), true);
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
        timers.locals.push_at(scope.clone(), place.start(), lhs.text().to_owned(), is_timer);
    }
}

fn go_timer_bindings(tree: &SyntaxTree<'_>) -> GoTimerBindings {
    let mut timers = GoTimerBindings { locals: ScopedBindings::default(), fields: HashSet::new() };
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        if place.kind() == "field_declaration" && place.field("type").is_some_and(|node| is_go_timer_type(node.text())) {
            for name in place.children().filter(|child| child.is_field("name") && child.kind() == "field_identifier") {
                timers.fields.insert(name.text().to_owned());
            }
        }
        if matches!(place.kind(), "parameter_declaration" | "variadic_parameter_declaration")
            && let Some(func_scope) = go_function_parameter_scope(place)
        {
            let is_timer = place.field("type").is_some_and(|node| is_go_timer_type(node.text()));
            for name in place.children().filter(|child| child.is_field("name") && child.kind() == "identifier") {
                timers.locals.push(func_scope.clone(), name.text().to_owned(), is_timer);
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

fn go_timer_reset_offsets(tree: &SyntaxTree<'_>, bindings: &ScopedBindings) -> Vec<usize> {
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
        if !is_timer_receiver {
            continue;
        }
        let active = bindings.active_names_in_text(length, &WORD_IDENT, place.start(), SameScope::Latest);
        if !is_zero_length(length) && is_go_const_duration(length, &active) {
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
    let mut offsets: BTreeSet<usize> = super::starts_of_timers_scoped(&masked.code, syntax, |name, offset| bindings.is_active_at(name, offset, SameScope::Latest))
        .into_iter()
        .chain(go_timer_reset_offsets(tree, &bindings))
        .filter(|offset| !bounding_timers.contains(offset))
        .collect();
    for place in tree.places().filter(|place| place.kind() == "select_statement") {
        if is_single_case_timer_select(place, &bindings) {
            offsets.insert(place.start());
        }
    }
    offsets.extend(clock_loops_in(&masked, syntax));
    offsets.retain(|offset| !is_in_any_range(&synctest_ranges, *offset));
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
