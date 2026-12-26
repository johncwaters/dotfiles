use super::calls::{text_after, words_before};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::words_in;
use std::collections::HashSet;

const MAX_LENGTH_BYTES: usize = 80;
const MAX_WRAPPER_FLAGS: usize = 8;
const WORDS_BEFORE_A_COMMAND: [&str; 10] = ["do", "then", "else", "if", "while", "until", "exec", "command", "time", "env"];

static ASSIGNMENT: Pattern = Pattern::new(r#"(?m)^[ \t]*(?:(?:readonly|local|declare -\w+)[ \t]+)?([A-Z_][A-Z0-9_]*)=(["']?\.?\d)?"#);
static LENGTH: Pattern = Pattern::new(r#"^["']?(?:(\d*\.?\d+)[smhd]?|\$\{?([A-Z_][A-Z0-9_]*)\}?)["']?(?=[\s;&|)]|$)"#);

fn numeric_variables_in(text: &str) -> HashSet<&str> {
    let assignments = ASSIGNMENT.captures_in(text);
    let mut names: HashSet<&str> = assignments.iter().map(|assignment| assignment.group(1)).collect();
    for assignment in assignments.iter().filter(|assignment| assignment.group(2).is_empty()) {
        names.remove(assignment.group(1));
    }
    names
}

fn strip_wrapper_flags(before: &str) -> &str {
    let mut remaining = before;
    for _ in 0..MAX_WRAPPER_FLAGS {
        let word = remaining.rsplit(|ch: char| ch.is_ascii_whitespace()).next().unwrap_or_default();
        if !word.starts_with('-') {
            break;
        }
        remaining = remaining[..remaining.len() - word.len()].trim_end_matches([' ', '\t']);
    }
    remaining
}

fn starts_a_command(code: &str, start: usize) -> bool {
    let is_path_prefixed = code[..start].ends_with('/');
    let command_start = if is_path_prefixed { code[..start].rfind(|ch: char| ch.is_ascii_whitespace() || ";&|\n".contains(ch)).map_or(0, |index| index + 1) } else { start };
    if is_path_prefixed && !code[command_start..start].bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/._~+-".contains(&byte)) {
        return false;
    }
    let before = words_before(code, command_start).trim_end_matches([' ', '\t']);
    let without_flags = strip_wrapper_flags(before);
    let earlier_word = without_flags.rsplit(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_')).next().unwrap_or_default();
    command_start == 0 || before.is_empty() || before.ends_with(['\n', ';', '&', '|', '(', '{', '!', ')']) || WORDS_BEFORE_A_COMMAND.contains(&earlier_word)
}

fn is_constant(length: &str, numeric_variables: &HashSet<&str>) -> bool {
    LENGTH.captures_in(length).first().is_some_and(|found| {
        let (number, variable) = (found.group(1), found.group(2));
        number.bytes().any(|digit| (b'1'..=b'9').contains(&digit)) || numeric_variables.contains(variable)
    })
}

fn is_quoted_sleep_command(text: &str, range: &std::ops::Range<usize>) -> bool {
    let raw = &text[range.clone()];
    let inner = raw.strip_prefix('"').and_then(|tail| tail.strip_suffix('"')).or_else(|| raw.strip_prefix('\'').and_then(|tail| tail.strip_suffix('\'')));
    inner.is_some_and(|path| (path == "sleep" || path.ends_with("/sleep")) && !path.bytes().any(|byte| byte.is_ascii_whitespace()))
}

pub fn shell_sleeps_in(masked: &MaskedText) -> Vec<usize> {
    let numeric_variables = numeric_variables_in(masked.text);
    let has_constant_duration = |after_end: usize| {
        let after = text_after(masked.text, after_end, MAX_LENGTH_BYTES);
        let length = after.trim_start_matches([' ', '\t']);
        length.len() < after.len() && is_constant(length, &numeric_variables)
    };
    let mut offsets: Vec<usize> = words_in(&masked.code, "sleep").filter(|start| starts_a_command(&masked.code, *start) && has_constant_duration(*start + "sleep".len())).collect();
    let quoted =
        masked.strings().filter(|range| is_quoted_sleep_command(masked.text, range) && starts_a_command(&masked.code, range.start) && has_constant_duration(range.end)).map(|range| range.start);
    offsets.extend(quoted);
    offsets.sort_unstable();
    offsets
}
