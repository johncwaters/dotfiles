use super::clock_loops::clock_loops_in;
use super::lengths::is_fixed_length;
use super::renamed_names::renamed_names_in;
use super::syntax::syntax_of;
use crate::call_target::python::PythonTargets;
use crate::call_target::{ResolvedCall, Target};
use crate::language::Language::Python;
use crate::pattern::Pattern;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

static NUMERIC_EXPRESSION: Pattern = Pattern::new(r"^(?:\d[\d_]*(?:\.\d+)?|\.\d+)(?:\s*[-+*/]\s*(?:\d[\d_]*(?:\.\d+)?|\.\d+))*$");
pub(super) static ZERO_VALUE: Pattern = Pattern::new(r"^(?:0+(?:\.0*)?|[\w:.]*\bZERO)$");
static PY_TIMEDELTA: Pattern = Pattern::new(r"\btimedelta\s*\([^()]{1,120}\)");
static RUST_DURATION: Pattern = Pattern::new(r"\bDuration::(?:from_\w+|new)\s*\([^()]{1,120}\)");
static PYTHON_WORD: Pattern = Pattern::new(r"[A-Za-z_]\w*");

pub(super) fn is_nonzero_literal(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && !ZERO_VALUE.matches(trimmed) && (NUMERIC_EXPRESSION.matches(trimmed) || PY_TIMEDELTA.matches(trimmed) || RUST_DURATION.matches(trimmed))
}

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

struct PythonScopedConstant {
    scope: Range<usize>,
    is_constant: bool,
}

fn push_python_constant(bindings: &mut HashMap<String, Vec<PythonScopedConstant>>, scope: Range<usize>, name: String, is_constant: bool) {
    let entries = bindings.entry(name).or_default();
    if entries.last().is_some_and(|last| last.scope == scope && last.is_constant == is_constant) {
        return;
    }
    entries.push(PythonScopedConstant { scope, is_constant });
}

fn is_python_name_constant_at(bindings: &HashMap<String, Vec<PythonScopedConstant>>, name: &str, offset: usize) -> bool {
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

fn strip_outer_parens(text: &str) -> &str {
    let mut current = text.trim();
    while current.starts_with('(') && current.ends_with(')') && current.len() >= 2 {
        let inner = &current[1..current.len() - 1];
        let mut depth = 0_i32;
        let balanced = inner.bytes().all(|byte| {
            depth += i32::from(byte == b'(') - i32::from(byte == b')');
            depth >= 0
        });
        if !balanced || depth != 0 {
            break;
        }
        current = inner.trim();
    }
    current
}

fn is_zero_literal(text: &str) -> bool {
    let cleaned = strip_outer_parens(text).trim_end_matches(['u', 'i', 'f', 's', 'm', 'h', 'd', 'n']);
    !cleaned.is_empty() && cleaned.bytes().all(|byte| matches!(byte, b'0' | b'.' | b'_')) && cleaned.bytes().any(|byte| byte == b'0')
}

fn is_one_literal(text: &str) -> bool {
    let cleaned = strip_outer_parens(text).trim_end_matches(['u', 'i', 'f', 'n']);
    matches!(cleaned, "1" | "1.0" | "1.00")
}

pub(super) fn is_noop_aug_assign(operator: &str, rhs_text: &str) -> bool {
    (matches!(operator, "+=" | "-=" | "<<=" | ">>=" | "|=" | "^=") && is_zero_literal(rhs_text)) || (matches!(operator, "*=" | "/=") && is_one_literal(rhs_text))
}

pub(super) fn is_noop_self_assign(name: &str, rhs_text: &str) -> bool {
    let trimmed = strip_outer_parens(rhs_text);
    if trimmed == name {
        return true;
    }
    for (op, check_zero) in [("<<", true), (">>", true), ("+", true), ("-", true), ("|", true), ("^", true), ("*", false), ("/", false)] {
        if let Some((left, right)) = trimmed.split_once(op) {
            let (left, right) = (strip_outer_parens(left), strip_outer_parens(right));
            let is_id = if check_zero { is_zero_literal } else { is_one_literal };
            let is_commutative = matches!(op, "+" | "|" | "^" | "*");
            if (left == name && is_id(right)) || (is_commutative && right == name && is_id(left)) {
                return true;
            }
        }
    }
    false
}

pub(super) fn invalidate_innermost_scope(entries: &mut [(Range<usize>, bool)], offset: usize) {
    let target = entries
        .iter()
        .enumerate()
        .filter(|(_, (scope, _))| scope.start <= offset && offset < scope.end)
        .min_by_key(|(index, (scope, _))| (scope.end - scope.start, std::cmp::Reverse(*index)))
        .map(|(index, _)| index);
    if let Some(index) = target {
        entries[index].1 = false;
    }
}

const MAX_DURATION_TEXT_BYTES: usize = 512;
const MAX_DURATION_AST_NODES: usize = 64;

pub(super) fn compact_duration_text(node: Place<'_>) -> Option<String> {
    let raw = node.text().trim();
    if raw.len() <= MAX_DURATION_TEXT_BYTES {
        return Some(raw.to_owned());
    }
    let mut stack = vec![node];
    let mut compact = String::new();
    let mut visited = 0_usize;
    while let Some(current) = stack.pop() {
        visited += 1;
        if visited > MAX_DURATION_AST_NODES {
            return None;
        }
        if matches!(current.kind(), "comment" | "line_comment" | "block_comment") {
            continue;
        }
        let children: Vec<Place<'_>> = current.children().collect();
        if !children.is_empty() {
            stack.extend(children.into_iter().rev());
            continue;
        }
        let token = current.text().trim();
        if token.is_empty() {
            continue;
        }
        let needs_space =
            compact.bytes().last().is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_') && token.bytes().next().is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if compact.len() + usize::from(needs_space) + token.len() > MAX_DURATION_TEXT_BYTES {
            return None;
        }
        if needs_space {
            compact.push(' ');
        }
        compact.push_str(token);
    }
    Some(compact)
}

fn python_is_mutation(place: Place<'_>) -> Option<(String, usize)> {
    if place.kind() == "augmented_assignment"
        && let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
    {
        let op = place.operator().unwrap_or_default();
        let is_noop = compact_duration_text(right).is_some_and(|text| is_noop_aug_assign(op, &text));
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

fn invalidate_python_binding(bindings: &mut HashMap<String, Vec<PythonScopedConstant>>, name: &str, offset: usize) {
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

fn record_python_assignment(place: Place<'_>, scope: Range<usize>, bindings: &mut HashMap<String, Vec<PythonScopedConstant>>, members: &mut HashSet<String>, invalidations: &mut Vec<(String, usize)>) {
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
    let known: HashSet<&str> = PYTHON_WORD.ranges_in(&right_text).into_iter().map(|found| &right_text[found]).filter(|word| is_python_name_constant_at(bindings, word, place.start())).collect();
    if is_nonzero_literal(&right_text) || is_fixed_length(&right_text, &known) {
        push_python_constant(bindings, scope, left.text().to_owned(), true);
        return;
    }
    invalidations.push((left.text().to_owned(), place.start()));
}

struct PythonConstants {
    bindings: HashMap<String, Vec<PythonScopedConstant>>,
    members: HashSet<String>,
}

impl PythonConstants {
    fn names_in_text_at<'a>(&self, text: &'a str, offset: usize) -> HashSet<&'a str> {
        PYTHON_WORD.ranges_in(text).into_iter().map(|found| &text[found]).filter(|word| is_python_name_constant_at(&self.bindings, word, offset)).collect()
    }

    fn all_constant_names(&self) -> HashSet<String> {
        self.bindings.iter().filter(|(_, entries)| entries.iter().any(|entry| entry.is_constant)).map(|(name, _)| name.clone()).collect()
    }
}

fn record_python_params(function: Place<'_>, bindings: &mut HashMap<String, Vec<PythonScopedConstant>>) {
    let Some(params) = function.field("parameters") else {
        return;
    };
    let scope = function.range();
    for param in params.children().filter(|child| child.is_named()) {
        match param.kind() {
            "default_parameter" | "typed_default_parameter" => {
                if let (Some(name), Some(value)) = (param.field("name"), param.field("value")) {
                    push_python_constant(bindings, scope.clone(), name.text().to_owned(), is_nonzero_literal(value.text()));
                }
            }
            "identifier" => push_python_constant(bindings, scope.clone(), param.text().to_owned(), false),
            "typed_parameter" => {
                if let Some(name) = param.children().find(|child| child.kind() == "identifier") {
                    push_python_constant(bindings, scope.clone(), name.text().to_owned(), false);
                }
            }
            _ => {}
        }
    }
}

fn python_constants(tree: &SyntaxTree) -> PythonConstants {
    let mut bindings: HashMap<String, Vec<PythonScopedConstant>> = HashMap::new();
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
        invalidate_python_binding(&mut bindings, &name, offset);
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
        let active = constants.names_in_text_at(&first_argument, call.call_start);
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
    offsets.extend(unsignallable_python_waits(tree, &constants.all_constant_names()));
    if let Some(syntax) = syntax_of(Python) {
        offsets.extend(clock_loops_in(&masked, syntax));
    }
    offsets.extend(renamed_names_in(&masked));
    offsets.into_iter().collect()
}
