use super::lengths::{constant_names_in, is_zero_length};
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

pub(super) const MAX_DURATION_TEXT_BYTES: usize = 512;
const MAX_DURATION_AST_NODES: usize = 64;

static NUMERIC_EXPRESSION: Pattern = Pattern::new(r"^(?:\d[\d_]*(?:\.\d+)?|\.\d+)(?:\s*[-+*/]\s*(?:\d[\d_]*(?:\.\d+)?|\.\d+))*$");
pub(super) static PY_TIMEDELTA: Pattern = Pattern::new(r"\btimedelta\s*\([^()]{1,120}\)");
static RUST_DURATION: Pattern = Pattern::new(r"\bDuration::(?:from_\w+|new)\s*\([^()]{1,120}\)");
pub(super) static WORD_IDENT: Pattern = Pattern::new(r"\b[A-Za-z_]\w*\b");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SameScope {
    Conservative,
    Latest,
}

struct ScopedEntry {
    scope: Range<usize>,
    declared_at: usize,
    is_constant: bool,
}

#[derive(Default)]
pub(super) struct ScopedBindings {
    entries_by_name: HashMap<String, Vec<ScopedEntry>>,
}

impl ScopedBindings {
    pub(super) fn from_file_constants(text: &str) -> Self {
        let mut bindings = Self::default();
        let file_scope = 0..text.len().max(1);
        for name in constant_names_in(text) {
            bindings.push(file_scope.clone(), name.to_owned(), true);
        }
        bindings
    }

    pub(super) fn push(&mut self, scope: Range<usize>, name: String, is_constant: bool) {
        let declared_at = scope.start;
        self.push_at(scope, declared_at, name, is_constant);
    }

    pub(super) fn push_at(&mut self, scope: Range<usize>, declared_at: usize, name: String, is_constant: bool) {
        let entries = self.entries_by_name.entry(name).or_default();
        if entries.last().is_some_and(|last| last.scope == scope && last.declared_at == declared_at && last.is_constant == is_constant) {
            return;
        }
        entries.push(ScopedEntry { scope, declared_at, is_constant });
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.entries_by_name.contains_key(name)
    }

    pub(super) fn invalidate_innermost(&mut self, name: &str, offset: usize) {
        let Some(entries) = self.entries_by_name.get_mut(name) else {
            return;
        };
        let target = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.scope.start <= offset && offset < entry.scope.end && entry.declared_at <= offset)
            .min_by_key(|(index, entry)| (entry.scope.end - entry.scope.start, std::cmp::Reverse(*index)))
            .map(|(index, _)| index);
        if let Some(index) = target {
            entries[index].is_constant = false;
        }
    }

    pub(super) fn is_active_at(&self, name: &str, offset: usize, policy: SameScope) -> bool {
        let Some(entries) = self.entries_by_name.get(name) else {
            return false;
        };
        if policy == SameScope::Latest {
            return entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.scope.start <= offset && offset < entry.scope.end && entry.declared_at <= offset)
                .min_by_key(|(index, entry)| (entry.scope.end - entry.scope.start, std::cmp::Reverse(*index)))
                .is_some_and(|(_, entry)| entry.is_constant);
        }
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

    pub(super) fn active_names_at(&self, offset: usize, policy: SameScope) -> HashSet<&str> {
        self.entries_by_name.keys().filter(|name| self.is_active_at(name, offset, policy)).map(String::as_str).collect()
    }

    pub(super) fn active_names_in_text<'text>(&self, text: &'text str, word_pattern: &Pattern, offset: usize, policy: SameScope) -> HashSet<&'text str> {
        word_pattern.ranges_in(text).into_iter().map(|found| &text[found]).filter(|word| self.is_active_at(word, offset, policy)).collect()
    }

    pub(super) fn all_active_names(&self) -> HashSet<String> {
        self.entries_by_name.iter().filter(|(_, entries)| entries.iter().any(|entry| entry.is_constant)).map(|(name, _)| name.clone()).collect()
    }
}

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

pub(super) fn text_mentions_ident(text: &str, name: &str) -> bool {
    WORD_IDENT.ranges_in(text).into_iter().any(|found| &text[found] == name)
}

pub(super) fn is_nonzero_literal(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && !is_zero_length(trimmed) && (NUMERIC_EXPRESSION.matches(trimmed) || PY_TIMEDELTA.matches(trimmed) || RUST_DURATION.matches(trimmed))
}

fn strip_outer_parens(text: &str) -> &str {
    let mut current = text.trim();
    while current.starts_with('(') && current.ends_with(')') && current.len() >= 2 {
        let inner = &current[1..current.len() - 1];
        let mut depth = 0_i32;
        let is_balanced = inner.bytes().all(|byte| {
            depth += i32::from(byte == b'(') - i32::from(byte == b')');
            depth >= 0
        });
        if !is_balanced || depth != 0 {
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
    for (op, is_zero_identity) in [("<<", true), (">>", true), ("+", true), ("-", true), ("|", true), ("^", true), ("*", false), ("/", false)] {
        if let Some((left, right)) = trimmed.split_once(op) {
            let (left, right) = (strip_outer_parens(left), strip_outer_parens(right));
            let is_identity = if is_zero_identity { is_zero_literal } else { is_one_literal };
            let is_commutative = matches!(op, "+" | "|" | "^" | "*");
            if (left == name && is_identity(right)) || (is_commutative && right == name && is_identity(left)) {
                return true;
            }
        }
    }
    false
}
