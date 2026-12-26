use crate::pattern::Pattern;
use crate::source::dart::DartCode;
use crate::source::masked::MaskedText;
use std::ops::Range;

static BUTTON: Pattern = Pattern::new(r"\b[A-Z]\w*Button(?:\.\w+)?(?=\()|\b(?:Button|InputChip|ActionChip)(?=\()");
static LABEL_ARGUMENT: Pattern = Pattern::new(r"^\s*(?:child|label|text|title|icon)\s*:");
static LABEL_TERNARY: Pattern = Pattern::new(r"^\s*\w+\s*:[^,(){}\[\]]*\s\?\s");
static TEXT_TERNARY: Pattern = Pattern::new(r"\bText\([^(){}\[\]]*\s\?\s");
static SPINNER: Pattern = Pattern::new(r"\b\w*(?:ProgressIndicator|Spinner|Loader)\(");
static PROGRESS_WORD: Pattern = Pattern::new(
    r#"["'](?:Loading|Saving|Submitting|Sending|Deleting|Updating|Creating|Publishing|Processing|Uploading|Analy[sz]ing|Generating|Exporting|Importing|Syncing|Connecting|Committing|Retrying|Fetching|Applying)\b"#,
);
static COUNT: Pattern = Pattern::new(r"\$(?:\w*[cC]ount\b|\w*[tT]otal\w*|\{[^{}]*(?:\w*[cC]ount\b|\.length\b|[tT]otal)[^{}]*\})");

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
