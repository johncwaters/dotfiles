use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const SYNCTEST_PACKAGE: &str = "testing/synctest";
const GO_LEXICAL_SCOPES: [&str; 12] = [
    "source_file",
    "block",
    "function_declaration",
    "method_declaration",
    "func_literal",
    "if_statement",
    "for_statement",
    "communication_case",
    "expression_case",
    "default_case",
    "type_case",
    "type_communication_case",
];

pub fn synctest_ranges_in(tree: &SyntaxTree<'_>) -> Vec<Range<usize>> {
    if !tree.text.contains(SYNCTEST_PACKAGE) {
        return Vec::new();
    }
    let mut aliases: HashSet<&str> = HashSet::new();
    let mut has_dot_import = false;
    for place in tree.places().filter(|node| node.kind() == "import_spec") {
        let Some(path) = place.field("path").map(|node| node.text().trim_matches(['"', '`'])) else {
            continue;
        };
        if path != SYNCTEST_PACKAGE {
            continue;
        }
        match place.field("name").map(Place::text) {
            Some("_") => {}
            Some(".") => has_dot_import = true,
            Some(alias) => {
                aliases.insert(alias);
            }
            None => {
                aliases.insert("synctest");
            }
        }
    }
    if aliases.is_empty() && !has_dot_import {
        return Vec::new();
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for place in tree.places().filter(|node| node.kind() == "call_expression") {
        let Some(callee) = place.field("function") else {
            continue;
        };
        let is_synctest_call = match callee.kind() {
            "selector_expression" => callee.field("operand").is_some_and(|owner| aliases.contains(owner.text())) && callee.field("field").is_some_and(|field| matches!(field.text(), "Test" | "Run")),
            "identifier" => has_dot_import && matches!(callee.text(), "Test" | "Run"),
            _ => false,
        };
        if !is_synctest_call {
            continue;
        }
        let Some(arguments) = place.field("arguments") else {
            continue;
        };
        for argument in arguments.children().filter(|child| child.kind() == "func_literal") {
            let range = argument.range();
            if ranges.last().is_none_or(|earlier| earlier.end <= range.start) {
                ranges.push(range);
            }
        }
    }
    ranges
}

pub fn is_in_any_range(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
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

fn is_new_timer_call(place: Place<'_>) -> bool {
    let node = unwrap_go_parens(place);
    if node.kind() != "call_expression" {
        return false;
    }
    let Some(callee) = node.field("function").filter(|child| child.kind() == "selector_expression") else {
        return false;
    };
    callee.field("operand").map(Place::text) == Some("time") && callee.field("field").map(Place::text) == Some("NewTimer")
}

fn is_timer_type(type_text: &str) -> bool {
    matches!(type_text.trim().trim_start_matches('*').trim(), "time.Timer")
}

fn unwrap_channel_receive(communication: Place<'_>) -> Option<Place<'_>> {
    let receive = match communication.kind() {
        "receive_statement" => communication.field("right")?,
        "unary_expression" => communication,
        _ => return None,
    };
    (receive.kind() == "unary_expression" && receive.operator() == Some("<-")).then(|| receive.field("operand")).flatten()
}

fn is_timer_channel_expr(expr: Place<'_>, active: &ActiveTimers<'_>) -> bool {
    let unwrapped = unwrap_go_parens(expr);
    if unwrapped.kind() == "call_expression"
        && let Some(callee) = unwrapped.field("function").filter(|node| node.kind() == "selector_expression")
        && callee.field("operand").map(Place::text) == Some("time")
        && callee.field("field").map(Place::text) == Some("After")
    {
        return true;
    }
    if unwrapped.kind() != "selector_expression" || unwrapped.field("field").map(Place::text) != Some("C") {
        return false;
    }
    let Some(owner) = unwrapped.field("operand").map(unwrap_go_parens) else {
        return false;
    };
    is_new_timer_call(owner) || (owner.kind() == "identifier" && active.lookup(owner.text()).is_some())
}

fn enclosing_select_for_channel_receive(selector_c: Place<'_>) -> Option<usize> {
    let receive = selector_c.parent().filter(|node| node.kind() == "unary_expression" && node.operator() == Some("<-"))?;
    let comm_or_case = receive.parent()?;
    let case_node = if comm_or_case.kind() == "receive_statement" { comm_or_case.parent()? } else { comm_or_case };
    if case_node.kind() != "communication_case" {
        return None;
    }
    case_node.parent().filter(|node| node.kind() == "select_statement").map(Place::id)
}

fn is_negated_stop_condition(condition: Place<'_>, var_name: &str) -> bool {
    let node = unwrap_go_parens(condition);
    if node.kind() != "unary_expression" || node.operator() != Some("!") {
        return false;
    }
    let Some(call) = node.field("operand").map(unwrap_go_parens).filter(|child| child.kind() == "call_expression") else {
        return false;
    };
    let Some(callee) = call.field("function").filter(|child| child.kind() == "selector_expression") else {
        return false;
    };
    let has_no_args = call.field("arguments").is_some_and(|args| args.children().all(|child| !child.is_named()));
    has_no_args && callee.field("operand").map(Place::text) == Some(var_name) && callee.field("field").map(Place::text) == Some("Stop")
}

fn block_has_reset_on(block: Place<'_>, var_name: &str) -> bool {
    for (seen, node) in block.within().enumerate() {
        if seen >= 64 {
            return true;
        }
        if node.kind() == "call_expression"
            && let Some(callee) = node.field("function").filter(|child| child.kind() == "selector_expression")
            && callee.field("operand").map(Place::text) == Some(var_name)
            && callee.field("field").map(Place::text) == Some("Reset")
        {
            return true;
        }
    }
    false
}

fn is_drain_after_stop(selector_c: Place<'_>, var_name: &str) -> bool {
    let Some(receive) = selector_c.parent().filter(|node| node.kind() == "unary_expression" && node.operator() == Some("<-")) else {
        return false;
    };
    let mut current = receive;
    for _ in 0..8 {
        let Some(parent) = current.parent() else {
            return false;
        };
        if parent.kind() == "if_statement" {
            return current.is_field("consequence") && parent.field("condition").is_some_and(|cond| is_negated_stop_condition(cond, var_name)) && !block_has_reset_on(current, var_name);
        }
        current = parent;
    }
    false
}

struct TimerUse {
    is_allowed: bool,
    is_select_arm: bool,
    reset_call_start: Option<usize>,
}

impl TimerUse {
    const DISALLOWED: Self = Self { is_allowed: false, is_select_arm: false, reset_call_start: None };
    const ALLOWED: Self = Self { is_allowed: true, is_select_arm: false, reset_call_start: None };
    const SELECT_ARM: Self = Self { is_allowed: true, is_select_arm: true, reset_call_start: None };
}

fn is_allowed_timer_use(ident: Place<'_>, bounding_selects: &HashSet<usize>) -> TimerUse {
    let Some(parent) = ident.parent() else {
        return TimerUse::DISALLOWED;
    };
    if parent.kind() == "selector_expression" && ident.is_field("operand") {
        let field = parent.field("field").map(Place::text).unwrap_or_default();
        if field == "C" {
            if enclosing_select_for_channel_receive(parent).is_some_and(|select_id| bounding_selects.contains(&select_id)) {
                return TimerUse::SELECT_ARM;
            }
            return TimerUse { is_allowed: is_drain_after_stop(parent, ident.text()), is_select_arm: false, reset_call_start: None };
        }
        if matches!(field, "Stop" | "Reset")
            && let Some(call) = parent.parent().filter(|node| node.kind() == "call_expression" && parent.is_field("function"))
        {
            return TimerUse { is_allowed: true, is_select_arm: false, reset_call_start: (field == "Reset").then(|| call.start()) };
        }
        return TimerUse::DISALLOWED;
    }
    if parent.kind() == "binary_expression" && matches!(parent.operator(), Some("==" | "!=")) {
        let other_is_nil = parent.field("left").is_some_and(|side| side.kind() == "nil") || parent.field("right").is_some_and(|side| side.kind() == "nil");
        return if other_is_nil { TimerUse::ALLOWED } else { TimerUse::DISALLOWED };
    }
    if parent.kind() == "expression_list"
        && let Some(assign) = parent.parent().filter(|node| node.kind() == "assignment_statement" && parent.is_field("left") && node.operator() == Some("="))
        && let Some(rhs) = assign.field("right").and_then(|list| list.children().find(|child| child.is_named()))
    {
        return if rhs.kind() == "nil" || is_new_timer_call(rhs) { TimerUse::ALLOWED } else { TimerUse::DISALLOWED };
    }
    TimerUse::DISALLOWED
}

fn is_non_value_ident(ident: Place<'_>) -> bool {
    let Some(parent) = ident.parent() else {
        return false;
    };
    (parent.kind() == "selector_expression" && ident.is_field("field")) || (parent.kind() == "keyed_element" && parent.first_child() == Some(ident))
}

struct ActiveEntry {
    scope_id: usize,
    binding_id: Option<usize>,
}

#[derive(Default)]
struct ActiveTimers<'tree> {
    by_name: HashMap<&'tree str, Vec<ActiveEntry>>,
    history: Vec<(usize, &'tree str)>,
}

impl<'tree> ActiveTimers<'tree> {
    fn pop_ended(&mut self, offset: usize) {
        while let Some(&(scope_end, name)) = self.history.last() {
            if scope_end > offset {
                break;
            }
            self.history.pop();
            if let Some(stack) = self.by_name.get_mut(name) {
                stack.pop();
            }
        }
    }

    fn push(&mut self, scope_id: usize, scope_end: usize, name: &'tree str, binding_id: Option<usize>) {
        self.by_name.entry(name).or_default().push(ActiveEntry { scope_id, binding_id });
        self.history.push((scope_end, name));
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.by_name.get(name)?.last()?.binding_id
    }

    fn lookup_in_scope(&self, scope_id: usize, name: &str) -> Option<usize> {
        let active = self.by_name.get(name)?.last()?;
        (active.scope_id == scope_id).then_some(active.binding_id).flatten()
    }
}

struct TimerBinding {
    new_timer_starts: Vec<usize>,
    has_select: bool,
    has_bad_use: bool,
    reset_starts: Vec<usize>,
}

struct ScopeState<'tree> {
    scopes: Vec<(usize, usize)>,
    active: ActiveTimers<'tree>,
    bindings: Vec<TimerBinding>,
    decl_ids: HashSet<usize>,
    inline_timers: Vec<(usize, usize)>,
    bounding_selects: HashSet<usize>,
}

impl<'tree> ScopeState<'tree> {
    fn new(file_end: usize) -> Self {
        Self { scopes: vec![(0, file_end)], active: ActiveTimers::default(), bindings: Vec::new(), decl_ids: HashSet::new(), inline_timers: Vec::new(), bounding_selects: HashSet::new() }
    }

    fn current_scope(&self) -> (usize, usize) {
        self.scopes.last().copied().unwrap_or((0, usize::MAX))
    }

    fn add_binding(&mut self, name: &'tree str, decl_id: usize, call_start: Option<usize>) {
        let (scope_id, scope_end) = self.current_scope();
        let binding_id = self.bindings.len();
        self.bindings.push(TimerBinding { new_timer_starts: call_start.into_iter().collect(), has_select: false, has_bad_use: false, reset_starts: Vec::new() });
        self.decl_ids.insert(decl_id);
        self.active.push(scope_id, scope_end, name, Some(binding_id));
    }

    fn record_var_spec(&mut self, place: Place<'tree>) {
        let (scope_id, scope_end) = self.current_scope();
        let names: Vec<Place> = place.children().filter(|child| child.is_field("name") && child.kind() == "identifier").collect();
        let values: Vec<Place> = place.field("value").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        let has_timer_type = place.field("type").is_some_and(|node| is_timer_type(node.text()));
        if values.is_empty() && has_timer_type {
            for name in names {
                self.add_binding(name.text(), name.id(), None);
            }
            return;
        }
        for (index, lhs) in names.into_iter().enumerate() {
            if let Some(rhs) = values.get(index).copied().filter(|node| is_new_timer_call(*node)) {
                self.add_binding(lhs.text(), lhs.id(), Some(rhs.start()));
                continue;
            }
            if has_timer_type && values.get(index).is_some_and(|node| node.kind() == "nil") {
                self.add_binding(lhs.text(), lhs.id(), None);
                continue;
            }
            self.active.push(scope_id, scope_end, lhs.text(), None);
        }
    }

    fn record_short_var(&mut self, place: Place<'tree>) {
        let (scope_id, scope_end) = self.current_scope();
        let left_nodes: Vec<Place> = place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        let right_nodes: Vec<Place> = place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        for (index, lhs) in left_nodes.into_iter().enumerate() {
            if lhs.kind() != "identifier" {
                continue;
            }
            let Some(rhs) = right_nodes.get(index).copied().filter(|node| is_new_timer_call(*node)) else {
                self.active.push(scope_id, scope_end, lhs.text(), None);
                continue;
            };
            if let Some(existing_id) = self.active.lookup_in_scope(scope_id, lhs.text()) {
                self.bindings[existing_id].new_timer_starts.push(rhs.start());
                self.decl_ids.insert(lhs.id());
                continue;
            }
            self.add_binding(lhs.text(), lhs.id(), Some(rhs.start()));
        }
    }

    fn record_assignment(&mut self, place: Place<'tree>) {
        if place.operator() != Some("=") {
            return;
        }
        let left_nodes: Vec<Place> = place.field("left").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        let right_nodes: Vec<Place> = place.field("right").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        for (index, lhs) in left_nodes.into_iter().enumerate() {
            if lhs.kind() == "identifier"
                && let Some(rhs) = right_nodes.get(index).copied().filter(|node| is_new_timer_call(*node))
                && let Some(existing_id) = self.active.lookup(lhs.text())
            {
                self.bindings[existing_id].new_timer_starts.push(rhs.start());
                self.decl_ids.insert(lhs.id());
            }
        }
    }

    fn record_select(&mut self, select: Place<'tree>) {
        let has_event_arm = select
            .children()
            .filter(|child| child.kind() == "communication_case")
            .filter_map(|case_node| case_node.field("communication"))
            .any(|comm| unwrap_channel_receive(comm).is_none_or(|channel| !is_timer_channel_expr(channel, &self.active)));
        if has_event_arm {
            self.bounding_selects.insert(select.id());
        }
    }

    fn record_inline_timer(&mut self, call: Place<'tree>) {
        if let Some(selector) = call.parent().filter(|node| node.kind() == "selector_expression" && node.field("field").map(Place::text) == Some("C"))
            && let Some(select_id) = enclosing_select_for_channel_receive(selector)
        {
            self.inline_timers.push((call.start(), select_id));
        }
    }

    fn record_identifier_use(&mut self, ident: Place<'tree>) {
        if self.decl_ids.contains(&ident.id()) || is_non_value_ident(ident) {
            return;
        }
        let Some(binding_id) = self.active.lookup(ident.text()) else {
            return;
        };
        let usage = is_allowed_timer_use(ident, &self.bounding_selects);
        let entry = &mut self.bindings[binding_id];
        entry.has_select |= usage.is_select_arm;
        entry.has_bad_use |= !usage.is_allowed;
        entry.reset_starts.extend(usage.reset_call_start);
    }
}

pub fn bounding_timer_offsets_in(tree: &SyntaxTree<'_>) -> HashSet<usize> {
    if !tree.text.contains("NewTimer") {
        return HashSet::new();
    }
    let mut state = ScopeState::new(tree.text.len().max(1));
    for place in tree.places() {
        while state.scopes.pop_if(|(_, end)| *end <= place.start()).is_some() {}
        state.active.pop_ended(place.start());
        match place.kind() {
            "var_spec" => state.record_var_spec(place),
            "short_var_declaration" => state.record_short_var(place),
            "assignment_statement" => state.record_assignment(place),
            "select_statement" => state.record_select(place),
            "call_expression" if is_new_timer_call(place) => state.record_inline_timer(place),
            "identifier" => state.record_identifier_use(place),
            _ => {}
        }
        if GO_LEXICAL_SCOPES.contains(&place.kind()) {
            state.scopes.push((place.id(), place.range().end));
        }
    }
    let mut allowed: HashSet<usize> = state.inline_timers.into_iter().filter(|(_, select_id)| state.bounding_selects.contains(select_id)).map(|(start, _)| start).collect();
    for binding in state.bindings {
        if binding.has_select && !binding.has_bad_use {
            allowed.extend(binding.new_timer_starts);
            allowed.extend(binding.reset_starts);
        }
    }
    allowed
}
