use super::calls::{text_after, words_before};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::words_in;
use std::collections::HashSet;

const MAX_LENGTH_BYTES: usize = 80;
const WORDS_BEFORE_A_COMMAND: [&str; 9] = ["do", "then", "else", "if", "while", "until", "exec", "command", "time"];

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

fn starts_a_command(code: &str, start: usize) -> bool {
    let before = words_before(code, start).trim_end_matches([' ', '\t']);
    let earlier_word = before.rsplit(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_')).next().unwrap_or_default();
    start == 0 || before.is_empty() || before.ends_with(['\n', ';', '&', '|', '(', '{', '!', ')']) || WORDS_BEFORE_A_COMMAND.contains(&earlier_word)
}

fn is_constant(length: &str, numeric_variables: &HashSet<&str>) -> bool {
    LENGTH.captures_in(length).first().is_some_and(|found| {
        let (number, variable) = (found.group(1), found.group(2));
        number.bytes().any(|digit| (b'1'..=b'9').contains(&digit)) || numeric_variables.contains(variable)
    })
}

pub fn shell_sleeps_in(masked: &MaskedText) -> Vec<usize> {
    let numeric_variables = numeric_variables_in(masked.text);
    let sleeps = words_in(&masked.code, "sleep").filter(|start| starts_a_command(&masked.code, *start));
    let is_constant_sleep = |start: &usize| {
        let after = text_after(masked.text, start + "sleep".len(), MAX_LENGTH_BYTES);
        let length = after.trim_start_matches([' ', '\t']);
        length.len() < after.len() && is_constant(length, &numeric_variables)
    };
    sleeps.filter(is_constant_sleep).collect()
}
