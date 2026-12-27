use super::calls::is_refused_timer;
use super::clock_loops::clock_loops_in;
use super::lengths::is_fixed_length;
use super::other_trees::compact_duration_text;
use super::script_imports::renamed_timers_in;
use super::syntax::syntax_of;
use crate::call_target::script::ScriptTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::TypeScript;
use crate::pattern::Pattern;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

const AWAITED_SLEEP_NAMES: [&str; 4] = ["sleep", "delay", "waitForTimeout", "wait"];
static NUMERIC_VALUE: Pattern = Pattern::new(r"^(?:\d[\d_]*(?:\.\d+)?|\.\d+)(?:\s*[-+*/]\s*(?:\d[\d_]*(?:\.\d+)?|\.\d+))*$");
static ZERO_NUMBER: Pattern = Pattern::new(r"^[+-]?0+(?:\.0*)?$");
static DURATION_CTOR: Pattern = Pattern::new(r"\b(?:Temporal\.Duration\.from|Duration\.from(?:Millis|Seconds|Minutes|Hours|Object|ISO)?|ms)\s*\(");
static UPPERCASE: Pattern = Pattern::new(r"^_*[A-Z][A-Z0-9_]*$");
static WORD_NAME: Pattern = Pattern::new(r"[A-Za-z_$][\w$]*");

struct ScopedConstant {
    scope: Range<usize>,
    is_constant: bool,
}

struct ScriptConstants {
    bindings: HashMap<String, Vec<ScopedConstant>>,
    member_constants: HashSet<String>,
}

fn push_scoped_constant(bindings: &mut HashMap<String, Vec<ScopedConstant>>, scope: Range<usize>, name: String, is_constant: bool) {
    let entries = bindings.entry(name).or_default();
    if entries.last().is_some_and(|last| last.scope == scope && last.is_constant == is_constant) {
        return;
    }
    entries.push(ScopedConstant { scope, is_constant });
}

fn is_name_constant_at(bindings: &HashMap<String, Vec<ScopedConstant>>, name: &str, offset: usize) -> bool {
    let Some(entries) = bindings.get(name) else {
        return false;
    };
    let mut best: Option<(usize, bool)> = None;
    for entry in entries {
        if !entry.scope.contains(&offset) {
            continue;
        }
        let span = entry.scope.end - entry.scope.start;
        if best.is_none_or(|(best_span, best_const)| span < best_span || (span == best_span && best_const && !entry.is_constant)) {
            best = Some((span, entry.is_constant));
        }
    }
    best.is_some_and(|(_, is_constant)| is_constant)
}

fn unwrap_value(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "as_expression" | "satisfies_expression" | "non_null_expression");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn is_constant_duration_expression(expression: Place<'_>, bindings: &HashMap<String, Vec<ScopedConstant>>, offset: usize) -> bool {
    let mut pending = vec![expression];
    for _ in 0..24 {
        let Some(current) = pending.pop() else {
            return true;
        };
        let node = unwrap_value(current);
        let text = node.text().trim();
        if NUMERIC_VALUE.matches(text) {
            if ZERO_NUMBER.matches(text) {
                return false;
            }
            continue;
        }
        if DURATION_CTOR.matches(text) {
            if !text.bytes().any(|byte| (b'1'..=b'9').contains(&byte)) {
                return false;
            }
            continue;
        }
        if node.kind() == "binary_expression" {
            let (Some(left), Some(right)) = (node.field("left"), node.field("right")) else {
                return false;
            };
            pending.push(left);
            pending.push(right);
            continue;
        }
        if node.kind() == "identifier" && (UPPERCASE.matches(text) || is_name_constant_at(bindings, text, offset)) {
            continue;
        }
        return false;
    }
    false
}

fn collect_object_constants(owner_name: &str, object: Place<'_>, bindings: &HashMap<String, Vec<ScopedConstant>>, offset: usize, members: &mut HashSet<String>) {
    for child in object.children().filter(|child| child.kind() == "pair") {
        let (Some(key), Some(value)) = (child.field("key"), child.field("value")) else {
            continue;
        };
        if is_constant_duration_expression(value, bindings, offset) {
            let key_text = key.text().trim_matches(['"', '\'', '`']);
            members.insert(format!("{owner_name}.{key_text}"));
            members.insert(format!("{owner_name}[\"{key_text}\"]"));
            members.insert(format!("{owner_name}['{key_text}']"));
        }
    }
}

const MAX_DURATION_TEXT_BYTES: usize = 512;

fn is_function_scope_kind(kind: &str) -> bool {
    matches!(kind, "program" | "function_declaration" | "generator_function_declaration" | "function_expression" | "generator_function" | "arrow_function" | "method_definition")
}

fn is_block_scope_kind(kind: &str) -> bool {
    matches!(kind, "program" | "statement_block" | "for_statement" | "for_in_statement" | "switch_body")
}

fn pattern_identifiers(pattern: Place<'_>) -> Vec<String> {
    pattern.within().filter(|node| matches!(node.kind(), "identifier" | "shorthand_property_identifier_pattern")).map(|node| node.text().to_owned()).collect()
}

fn collect_function_params(function: Place<'_>, bindings: &mut HashMap<String, Vec<ScopedConstant>>) {
    let scope = function.range();
    if let Some(single) = function.field("parameter").filter(|node| node.kind() == "identifier") {
        push_scoped_constant(bindings, scope, single.text().to_owned(), false);
        return;
    }
    let Some(params) = function.field("parameters") else {
        return;
    };
    for param in params.children().filter(|child| child.is_named()) {
        let pattern = param.field("pattern").unwrap_or(param);
        let has_fixed_default = param.field("value").is_some_and(|value| is_constant_duration_expression(value, bindings, function.start()));
        if pattern.kind() == "identifier" {
            push_scoped_constant(bindings, scope.clone(), pattern.text().to_owned(), has_fixed_default);
            continue;
        }
        for name in pattern_identifiers(pattern) {
            push_scoped_constant(bindings, scope.clone(), name, false);
        }
    }
}

fn script_mutation_at(place: Place<'_>) -> Option<(String, usize)> {
    match place.kind() {
        "augmented_assignment_expression" => {
            let (left, right) = (place.field("left").filter(|node| node.kind() == "identifier")?, place.field("right")?);
            let op = place.operator().unwrap_or_default();
            (right.text().len() > MAX_DURATION_TEXT_BYTES || !super::other_trees::is_noop_aug_assign(op, right.text())).then(|| (left.text().to_owned(), place.start()))
        }
        "update_expression" => place.field("argument").filter(|node| node.kind() == "identifier").map(|arg| (arg.text().to_owned(), place.start())),
        "assignment_expression" => {
            let (left, right) = (place.field("left").filter(|node| node.kind() == "identifier")?, place.field("right")?);
            let mentions_self = right.text().len() <= 160 && right.within().any(|node| node.kind() == "identifier" && node.text() == left.text());
            (mentions_self && !super::other_trees::is_noop_self_assign(left.text(), right.text())).then(|| (left.text().to_owned(), place.start()))
        }
        _ => None,
    }
}

fn invalidate_script_binding(bindings: &mut HashMap<String, Vec<ScopedConstant>>, name: &str, offset: usize) {
    let Some(entries) = bindings.get_mut(name) else {
        return;
    };
    let target = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.scope.start <= offset && offset < entry.scope.end)
        .min_by_key(|(index, entry)| (entry.scope.end - entry.scope.start, std::cmp::Reverse(*index)))
        .map(|(index, _)| index);
    if let Some(index) = target {
        entries[index].is_constant = false;
    }
}

fn record_declarator_constant(place: Place<'_>, scope: Range<usize>, bindings: &mut HashMap<String, Vec<ScopedConstant>>, members: &mut HashSet<String>) {
    let (Some(pattern), Some(value)) = (place.field("name"), place.field("value")) else {
        return;
    };
    if pattern.kind() != "identifier" {
        return;
    }
    let inner = unwrap_value(value);
    if inner.kind() == "object" {
        collect_object_constants(pattern.text(), inner, bindings, place.start(), members);
    }
    let is_constant = compact_duration_text(inner).is_some() && is_constant_duration_expression(inner, bindings, place.start());
    push_scoped_constant(bindings, scope, pattern.text().to_owned(), is_constant);
}

fn collect_constants(tree: &SyntaxTree) -> ScriptConstants {
    let mut bindings: HashMap<String, Vec<ScopedConstant>> = HashMap::new();
    let mut member_constants = HashSet::new();
    let mut invalidations: Vec<(String, usize)> = Vec::new();
    let mut function_scopes: Vec<Range<usize>> = Vec::new();
    let mut block_scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while function_scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        while block_scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        if let Some(mutation) = script_mutation_at(place) {
            invalidations.push(mutation);
            continue;
        }
        if place.kind() == "variable_declarator" {
            let is_var = place.parent().is_some_and(|parent| parent.kind() == "variable_declaration");
            let scope = if is_var { function_scopes.last() } else { block_scopes.last() }.cloned().unwrap_or_else(|| place.range());
            record_declarator_constant(place, scope, &mut bindings, &mut member_constants);
        }
        if place.kind() == "assignment_expression"
            && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
            && (right.text().len() > MAX_DURATION_TEXT_BYTES
                || (!super::other_trees::is_noop_self_assign(left.text(), right.text()) && !is_constant_duration_expression(right, &bindings, place.start())))
        {
            invalidations.push((left.text().to_owned(), place.start()));
        }
        if matches!(place.kind(), "function_declaration" | "generator_function_declaration" | "function_expression" | "generator_function" | "arrow_function" | "method_definition") {
            collect_function_params(place, &mut bindings);
        }
        if is_function_scope_kind(place.kind()) {
            function_scopes.push(place.range());
        }
        if is_block_scope_kind(place.kind()) {
            block_scopes.push(place.range());
        }
    }
    for (name, offset) in invalidations {
        invalidate_script_binding(&mut bindings, &name, offset);
    }
    ScriptConstants { bindings, member_constants }
}

impl ScriptConstants {
    fn names_in_text_at<'a>(&self, text: &'a str, offset: usize) -> HashSet<&'a str> {
        WORD_NAME.ranges_in(text).into_iter().map(|found| &text[found]).filter(|word| is_name_constant_at(&self.bindings, word, offset)).collect()
    }

    fn is_duration_member(&self, expression: Place<'_>, offset: usize) -> bool {
        let unwrapped = unwrap_value(expression);
        let Some(receiver) = (unwrapped.kind() == "member_expression").then(|| unwrapped.field("object")).flatten() else {
            return false;
        };
        let receiver_text = receiver.text().trim();
        DURATION_CTOR.matches(receiver_text) || is_name_constant_at(&self.bindings, receiver_text, offset)
    }

    fn is_zero_expression(expression: Place<'_>) -> bool {
        let node = unwrap_value(expression);
        let text = node.text().trim();
        if ZERO_NUMBER.matches(text) {
            return true;
        }
        if node.kind() == "unary_expression" && matches!(node.operator(), Some("+" | "-")) {
            return node.field("argument").is_some_and(|arg| ZERO_NUMBER.matches(arg.text().trim()));
        }
        if node.kind() == "binary_expression" {
            let (Some(left), Some(right)) = (node.field("left"), node.field("right")) else {
                return false;
            };
            let left_zero = ZERO_NUMBER.matches(unwrap_value(left).text().trim());
            let right_zero = ZERO_NUMBER.matches(unwrap_value(right).text().trim());
            if node.operator() == Some("*") {
                return left_zero || right_zero;
            }
            if matches!(node.operator(), Some("+" | "-")) {
                return left_zero && right_zero;
            }
        }
        false
    }

    fn is_fixed_argument(&self, expression: Place<'_>, offset: usize) -> bool {
        let unwrapped = unwrap_value(expression);
        if matches!(unwrapped.kind(), "string" | "template_string") || Self::is_zero_expression(unwrapped) {
            return false;
        }
        let Some(compacted) = compact_duration_text(expression) else {
            return false;
        };
        let text = compacted.trim();
        if text.is_empty() {
            return false;
        }
        let compact: String = text.chars().filter(|letter| !letter.is_whitespace()).collect();
        if self.member_constants.contains(&compact) || self.is_duration_member(expression, offset) {
            return true;
        }
        if DURATION_CTOR.matches(text) {
            return text.bytes().any(|byte| (b'1'..=b'9').contains(&byte));
        }
        let active = self.names_in_text_at(text, offset);
        if is_fixed_length(text, &active) {
            return true;
        }
        let words = WORD_NAME.ranges_in(text);
        !words.is_empty() && words.into_iter().all(|found| active.contains(&text[found.clone()]) || UPPERCASE.matches(&text[found]))
    }
}

enum ScriptTimerKind {
    CallbackTimer,
    AwaitedSleep,
}

fn timer_kind_of(target: &Target) -> Option<ScriptTimerKind> {
    match target {
        Target::OwnMethod { .. } => None,
        Target::LocalFunction { name, .. } => AWAITED_SLEEP_NAMES.contains(&name.as_str()).then_some(ScriptTimerKind::AwaitedSleep),
        Target::Global(path) => match path.as_slice() {
            [name] if matches!(name.as_str(), "setTimeout" | "setInterval") => Some(ScriptTimerKind::CallbackTimer),
            [name] if matches!(name.as_str(), "sleep" | "delay" | "waitForTimeout") => Some(ScriptTimerKind::AwaitedSleep),
            [owner, method] if (owner == "cy" && method == "wait") || (owner == "scheduler" && method == "wait") => Some(ScriptTimerKind::AwaitedSleep),
            [.., method] if method == "waitForTimeout" => Some(ScriptTimerKind::AwaitedSleep),
            _ => None,
        },
        Target::Imported { module, path } => {
            let trimmed = module.strip_prefix("node:").unwrap_or(module);
            let name = path.last().map(String::as_str).unwrap_or_default();
            if trimmed == "timers" && matches!(name, "setTimeout" | "setInterval") {
                return Some(ScriptTimerKind::CallbackTimer);
            }
            if trimmed == "timers/promises" && matches!(name, "setTimeout" | "setInterval" | "wait") {
                return Some(ScriptTimerKind::AwaitedSleep);
            }
            AWAITED_SLEEP_NAMES.contains(&name).then_some(ScriptTimerKind::AwaitedSleep)
        }
    }
}

fn call_arguments<'tree>(call: &ResolvedCall<'tree>) -> Vec<Place<'tree>> {
    let Some(arguments) = call.arguments else {
        return Vec::new();
    };
    let mut items: Vec<Place> = arguments.children().filter(|child| child.is_named()).collect();
    if call.skips_first_argument && !items.is_empty() {
        items.remove(0);
    }
    items
}

fn is_awaited_or_returned(call: Place<'_>) -> bool {
    call.parent().is_some_and(|parent| matches!(parent.kind(), "await_expression" | "return_statement" | "arrow_function" | "array" | "arguments"))
}

fn refuses_script_call(call: &ResolvedCall<'_>, kind: ScriptTimerKind, constants: &ScriptConstants, code: &str) -> bool {
    match kind {
        ScriptTimerKind::CallbackTimer => {
            if call.is_callback {
                return true;
            }
            let arguments = call_arguments(call);
            if arguments.len() >= 2 && constants.is_fixed_argument(arguments[1], call.call_start) {
                return true;
            }
            if call.skips_first_argument {
                return arguments.get(1).is_none_or(|delay| constants.is_fixed_argument(*delay, call.call_start));
            }
            let callee_end = call.call.field("function").map_or(call.call_start, |callee| callee.range().end);
            let open_paren = code[callee_end..].find('(').map_or(callee_end, |offset| callee_end + offset + 1);
            let delay_text = arguments.get(1).copied().map_or("", Place::text);
            let active_names = if delay_text.len() <= MAX_DURATION_TEXT_BYTES { constants.names_in_text_at(delay_text, call.call_start) } else { HashSet::new() };
            is_refused_timer(code, &(call.call_start..open_paren), &active_names)
        }
        ScriptTimerKind::AwaitedSleep => {
            if call.is_callback {
                return true;
            }
            if call.target.last_name() == Some("delay") && !is_awaited_or_returned(call.call) {
                return false;
            }
            call_arguments(call).first().is_some_and(|delay| constants.is_fixed_argument(*delay, call.call_start))
        }
    }
}

fn record_timeout_bindings(place: Place<'_>, timeout_signals: &mut HashMap<String, usize>, local_buffers: &mut HashSet<String>) {
    let (Some(name), Some(value)) = (place.field("name"), place.field("value")) else {
        return;
    };
    if name.kind() != "identifier" {
        return;
    }
    if value.text().contains("AbortSignal.timeout(") {
        timeout_signals.insert(name.text().to_owned(), place.start());
    }
    if value.text().contains("SharedArrayBuffer(") {
        local_buffers.insert(name.text().to_owned());
    }
}

fn is_unsignallable_script_call(call: Place<'_>, constants: &ScriptConstants, timeout_signals: &HashMap<String, usize>, local_buffers: &HashSet<String>) -> bool {
    let Some(callee) = call.field("function") else {
        return false;
    };
    let property = (callee.kind() == "member_expression").then(|| callee.field("property").map(Place::text)).flatten();
    let is_atomics = property == Some("wait") && callee.field("object").is_some_and(|object| object.text() == "Atomics" || object.field("property").map(Place::text) == Some("Atomics"));
    if is_atomics {
        let arguments: Vec<Place> = call.field("arguments").map(|list| list.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
        let is_private_buffer =
            arguments.first().is_some_and(|arg| arg.range().len() <= MAX_DURATION_TEXT_BYTES && (arg.text().contains("SharedArrayBuffer(") || local_buffers.contains(arg.text().trim())));
        return arguments.len() >= 4 && is_private_buffer && constants.is_fixed_argument(arguments[3], call.start());
    }
    if !(callee.kind() == "identifier" && callee.text() == "once") && !matches!(property, Some("once" | "addEventListener")) {
        return false;
    }
    let arguments: Vec<Place> = call.field("arguments").map(|list| list.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
    if !arguments.iter().any(|argument| argument.range().len() <= 16 && matches!(argument.text().trim(), "'abort'" | "\"abort\"")) {
        return false;
    }
    let callee_text = callee.text();
    let is_callee_signal =
        callee_text.len() <= MAX_DURATION_TEXT_BYTES && (callee_text.contains("AbortSignal.timeout(") || timeout_signals.keys().any(|signal| callee_text.starts_with(&format!("{signal}."))));
    is_callee_signal
        || arguments.first().is_some_and(|arg| arg.range().len() <= MAX_DURATION_TEXT_BYTES && (arg.text().contains("AbortSignal.timeout(") || timeout_signals.contains_key(arg.text().trim())))
}

fn unsignallable_script_timeouts(tree: &SyntaxTree, constants: &ScriptConstants) -> Vec<usize> {
    if !tree.text.contains("AbortSignal.timeout") && !tree.text.contains("SharedArrayBuffer") {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    let mut timeout_signals: HashMap<String, usize> = HashMap::new();
    let mut local_buffers: HashSet<String> = HashSet::new();
    for place in tree.places() {
        if place.kind() == "variable_declarator" {
            record_timeout_bindings(place, &mut timeout_signals, &mut local_buffers);
        }
        if place.kind() == "call_expression" && is_unsignallable_script_call(place, constants, &timeout_signals, &local_buffers) {
            offsets.push(place.start());
        }
    }
    offsets
}

fn is_dynamic_wait_for_timeout(call: Place<'_>) -> bool {
    let Some(callee) = call.field("function").map(unwrap_value) else {
        return false;
    };
    let is_own_receiver = |receiver: Option<Place<'_>>| receiver.map(unwrap_value).is_some_and(|node| node.kind() == "this");
    if callee.kind() == "member_expression" {
        return callee.field("property").is_some_and(|prop| prop.text() == "waitForTimeout") && !is_own_receiver(callee.field("object"));
    }
    if callee.kind() == "subscript_expression" {
        return callee.field("index").is_some_and(|index| index.text().trim_matches(['"', '\'', '`']) == "waitForTimeout") && !is_own_receiver(callee.field("object"));
    }
    false
}

fn dynamic_wait_for_timeouts(tree: &SyntaxTree, constants: &ScriptConstants, targets: &ScriptTargets<'_>) -> Vec<usize> {
    let own_starts: HashSet<usize> =
        targets.calls.iter().filter(|resolved| matches!(resolved.target, Target::OwnMethod { .. } | Target::LocalFunction { .. })).map(|resolved| resolved.call_start).collect();
    let mut offsets = Vec::new();
    for place in tree.places().filter(|place| place.kind() == "call_expression") {
        if own_starts.contains(&place.start()) || !is_dynamic_wait_for_timeout(place) {
            continue;
        }
        let first_arg = place.field("arguments").and_then(|list| list.children().find(|child| child.is_named()));
        if first_arg.is_some_and(|delay| constants.is_fixed_argument(delay, place.start())) {
            offsets.push(place.start());
        }
    }
    offsets
}

pub fn script_timers_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(TypeScript);
    let targets = ScriptTargets::of(tree);
    let constants = collect_constants(tree);
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        if let Some(kind) = timer_kind_of(&call.target)
            && refuses_script_call(call, kind, &constants, &masked.code)
        {
            offsets.insert(call.call_start);
        }
    }
    offsets.extend(dynamic_wait_for_timeouts(tree, &constants, &targets));
    offsets.extend(unsignallable_script_timeouts(tree, &constants));
    if let Some(syntax) = syntax_of(TypeScript) {
        offsets.extend(clock_loops_in(&masked, syntax));
    }
    offsets.extend(renamed_timers_in(&masked));
    offsets.into_iter().collect()
}
