use crate::pattern::Pattern;
use crate::source::dart::DartCode;
use crate::source::masked::MaskedText;
use std::ops::Range;

static BUTTON: Pattern = Pattern::new(r"\b[A-Z]\w*Button(?:\.\w+)?(?=\()|\b(?:Button|InputChip|ActionChip)(?=\()");
static LABEL_ARGUMENT: Pattern = Pattern::new(r"^\s*(?:child|label|text|title|icon)\s*:");
static LABEL_TERNARY: Pattern = Pattern::new(r"^\s*\w+\s*:[^,(){}\[\]]*\s\?\s");
static TEXT_TERNARY: Pattern = Pattern::new(r"\bText\([^(){}\[\]]*\s\?\s");
static SPINNER: Pattern = Pattern::new(r"\b\w*(?:ProgressIndicator|ActivityIndicator|Spinner|Loader)\(");
static PROGRESS_WORD: Pattern = Pattern::new(
    r#"["'](?:Loading|Saving|Submitting|Sending|Deleting|Updating|Creating|Publishing|Processing|Uploading|Analy[sz]ing|Generating|Exporting|Importing|Syncing|Connecting|Committing|Retrying|Fetching|Applying)(?:\s*(?:\.\.\.|…))?["']"#,
);
static COUNT: Pattern = Pattern::new(concat!(
    r"\$(?:(?:_)?count\b|[a-z0-9_]\w*Count\b|(?:_)?COUNT\b|(?:_)?total(?:\b|_|[A-Z])|[a-z0-9_]\w*Total(?:\b|_|[A-Z])",
    r"|\{[^{}]*(?:(?:\b|_)count\b|(?:\b|[a-z0-9_])Count\b|(?:\b|_)COUNT\b|\.length\b|(?:\b|_)total(?:\b|_|[A-Z])|(?:\b|[a-z0-9_])Total(?:\b|_|[A-Z]))[^{}]*\})"
));
static GENERIC_LABEL_ARGUMENT: Pattern = Pattern::new(r"^\s*(?:child|label|text|title)\s*:");
static TEXT_WIDGET: Pattern = Pattern::new(r"\bText(?=\()");
static GENERIC_WORD: Pattern = Pattern::new(r"(?i)^(?:submit|ok|confirm)[.!]*$");

fn states_shown_in(masked: &MaskedText) -> Vec<Range<usize>> {
    let in_code = [&TEXT_TERNARY, &SPINNER].into_iter().flat_map(|pattern| pattern.ranges_in(&masked.code));
    let in_text = [&PROGRESS_WORD, &COUNT].into_iter().flat_map(|pattern| pattern.ranges_in(masked.text));
    let mut states: Vec<Range<usize>> = in_code.chain(in_text).collect();
    states.sort_unstable_by_key(|state| state.start);
    states
}

fn carries_state(masked: &MaskedText, states: &[Range<usize>], label: &Range<usize>) -> bool {
    let first = states.partition_point(|state| state.start < label.start);
    states.get(first).is_some_and(|state| state.end <= label.end) || LABEL_TERNARY.matches(&masked.code[label.clone()])
}

pub fn stateful_buttons_in(masked: &MaskedText) -> Vec<usize> {
    let buttons = BUTTON.ranges_in(&masked.code);
    if buttons.is_empty() {
        return Vec::new();
    }
    let dart = DartCode::of(&masked.code);
    let states = states_shown_in(masked);
    let is_stateful = |button: &Range<usize>| {
        let arguments = dart.brackets.partner_of(button.end).map(|close_index| dart.brackets.parts_between(dart.code, button.end + 1..close_index));
        arguments.into_iter().flatten().filter(|argument| LABEL_ARGUMENT.matches(&masked.code[argument.clone()])).any(|label| carries_state(masked, &states, &label))
    };
    buttons.into_iter().filter(is_stateful).map(|button| button.start).collect()
}

fn trimmed_range(code: &str, range: Range<usize>) -> Range<usize> {
    let slice = &code[range.clone()];
    let leading = slice.len() - slice.trim_start().len();
    let trailing = slice.len() - slice.trim_end().len();
    let start = range.start + leading;
    let end = range.end.saturating_sub(trailing).max(start);
    start..end
}

fn strip_dart_string(raw: &str) -> Option<&str> {
    let body = raw.strip_prefix('r').unwrap_or(raw);
    for delimiter in ["\"\"\"", "'''", "\"", "'"] {
        if let Some(inner) = body.strip_prefix(delimiter).and_then(|rest| rest.strip_suffix(delimiter)) {
            return Some(inner.trim());
        }
    }
    None
}

fn is_generic_string_literal(masked: &MaskedText, strings: &[Range<usize>], value: Range<usize>) -> bool {
    let trimmed = trimmed_range(&masked.code, value);
    if trimmed.is_empty() {
        return false;
    }
    let index = strings.partition_point(|span| span.start < trimmed.start);
    let Some(span) = strings.get(index).filter(|span| span.start == trimmed.start && span.end == trimmed.end) else {
        return false;
    };
    strip_dart_string(&masked.text[span.clone()]).is_some_and(|inner| GENERIC_WORD.matches(inner))
}

fn label_has_generic_text(masked: &MaskedText, dart: &DartCode, strings: &[Range<usize>], label: &Range<usize>) -> bool {
    let Some(colon_offset) = masked.code[label.clone()].find(':') else {
        return false;
    };
    let value = (label.start + colon_offset + 1)..label.end;
    if is_generic_string_literal(masked, strings, value.clone()) {
        return true;
    }
    let Some(text_match) = TEXT_WIDGET.ranges_in(&masked.code[value.clone()]).into_iter().next() else {
        return false;
    };
    let open_paren = value.start + text_match.end;
    let Some(close_paren) = dart.brackets.partner_of(open_paren) else {
        return false;
    };
    let Some(first_arg) = dart.brackets.parts_between(dart.code, open_paren + 1..close_paren).into_iter().next() else {
        return false;
    };
    is_generic_string_literal(masked, strings, first_arg)
}

pub fn generic_buttons_in(masked: &MaskedText) -> Vec<usize> {
    let buttons = BUTTON.ranges_in(&masked.code);
    if buttons.is_empty() {
        return Vec::new();
    }
    let dart = DartCode::of(&masked.code);
    let strings: Vec<Range<usize>> = masked.strings().cloned().collect();
    let is_generic = |button: &Range<usize>| {
        let arguments = dart.brackets.partner_of(button.end).map(|close_index| dart.brackets.parts_between(dart.code, button.end + 1..close_index));
        arguments.into_iter().flatten().filter(|argument| GENERIC_LABEL_ARGUMENT.matches(&masked.code[argument.clone()])).any(|label| label_has_generic_text(masked, &dart, &strings, &label))
    };
    buttons.into_iter().filter(is_generic).map(|button| button.start).collect()
}
