use super::calls::{text_after, words_before};
use super::other_trees::is_noop_self_assign;
use super::shell_words::{extract_arithmetic_body, find_balanced_arithmetic_end, is_shell_redirection, scan_shell_word_end, scan_shell_word_from, split_shell_operands, unquote_shell_word};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::words_in;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

const MAX_LENGTH_BYTES: usize = 4096;
const MAX_SUBCOMMAND_BYTES: usize = 400;
const SHELL_KEYWORDS: [&str; 7] = ["do", "then", "else", "if", "while", "until", "builtin"];
const ASSIGNMENT_PREFIX_KEYWORDS: [&str; 4] = ["export", "readonly", "local", "declare"];
const SIMPLE_WRAPPERS: [&str; 2] = ["nohup", "setsid"];
const FLAG_VALUE_WRAPPERS: [&str; 4] = ["nice", "ionice", "chrt", "taskset"];
const ENV_VALUE_FLAGS: [&str; 5] = ["-u", "-C", "-S", "--unset", "--chdir"];
const SUDO_VALUE_FLAGS: [&str; 5] = ["-u", "-g", "-C", "-D", "-p"];
const STDBUF_VALUE_FLAGS: [&str; 3] = ["-i", "-o", "-e"];

static ASSIGNMENT_HEAD: Pattern = Pattern::new(r"(?m)(?:^|[;&|{(])[ \t]*(?:(?:then|do|else|if|elif)[ \t]+)*(?:(?:export|readonly|local|declare(?:[ \t]+-\w+)*)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=");
static PURE_NUMBER: Pattern = Pattern::new(r#"^["']?\+?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?[smhd]?["']?$"#);
static VARIABLE_REFERENCE: Pattern = Pattern::new(r#"^["']?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?["']?$"#);
static DEFAULT_NUMBER: Pattern = Pattern::new(r#"^["']?\$\{[A-Za-z_][A-Za-z0-9_]*:?[-=](["']?\+?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?[smhd]?["']?)\}["']?$"#);
static ARITH_TOKEN: Pattern = Pattern::new(r"0[xX][0-9A-Fa-f]+|\d+#[0-9A-Za-z@_]+|[A-Za-z_][A-Za-z0-9_]*|\d+");
static LENGTH: Pattern = Pattern::new(r#"^([^\s;&|)]+)"#);
static PATH_SLEEP: Pattern = Pattern::new(r"(?:/[A-Za-z0-9._-]+)+/sleep\b");
static SUBSHELL_HEAD: Pattern = Pattern::new(r"\b(?:ba|da|z)?sh\b");
static SUBSHELL_CALL: Pattern = Pattern::new(r#"^(?:ba|da|z)?sh[ \t]+(?:-[A-Za-z]+[ \t]+)*-[A-Za-z]*c[ \t]+(?:'([^'\n]{1,400})'|"([^"\n]{1,400})")"#);
static READ_TIMEOUT: Pattern = Pattern::new(r"^read\b([^\n;&|]{0,160})");
static READ_TIMEOUT_FLAG: Pattern = Pattern::new(r"(?:^|[ \t])-[A-Za-z]*t[ \t]*([^\s;&|)]+)");
static TIMEOUT_IDLE: Pattern = Pattern::new(
    r"^timeout\b[ \t]+(?:-[A-Za-z]+[ \t]+(?:\S+[ \t]+)?|--\S+[ \t]+)*([^\s;&|)]+)[ \t]+(?:tail[ \t]+-[A-Za-z]*f[ \t]+/dev/null|sleep[ \t]+inf(?:inity)?|cat[ \t]+/dev/zero|yes\b|pause\b)",
);

fn is_nonzero_number(text: &str) -> bool {
    if !PURE_NUMBER.matches(text) {
        return false;
    }
    let mantissa = text.split(['e', 'E']).next().unwrap_or(text);
    mantissa.bytes().any(|digit| (b'1'..=b'9').contains(&digit))
}

fn is_nonzero_arith_literal(token: &str) -> bool {
    let digits = token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")).or_else(|| token.split_once('#').map(|(_, rest)| rest)).unwrap_or(token);
    digits.bytes().any(|byte| byte != b'0')
}

fn is_constant_arithmetic(expression: &str, numeric_variables: &HashSet<String>) -> bool {
    let mut has_nonzero_digit = false;
    let mut has_variable = false;
    for found in ARITH_TOKEN.ranges_in(expression) {
        let token = &expression[found];
        if token.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            has_nonzero_digit |= is_nonzero_arith_literal(token);
            continue;
        }
        if !numeric_variables.contains(token) {
            return false;
        }
        has_variable = true;
    }
    has_nonzero_digit || has_variable
}

fn is_constant_arithmetic_word(operand: &str, numeric_variables: &HashSet<String>) -> bool {
    if !operand.contains("$((") {
        return false;
    }
    let mut cursor = 0_usize;
    let mut has_arithmetic = false;
    let mut has_nonzero = false;
    while let Some(relative) = operand[cursor..].find("$((") {
        let open = cursor + relative;
        let prefix = unquote_shell_word(&operand[cursor..open]);
        if !prefix.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'+' | b'.')) {
            return false;
        }
        has_nonzero |= prefix.bytes().any(|byte| (b'1'..=b'9').contains(&byte));
        let Some(end) = find_balanced_arithmetic_end(operand, open) else {
            return false;
        };
        let body = &operand[open + 3..end - 2];
        if body.trim().is_empty() {
            return false;
        }
        for found in ARITH_TOKEN.ranges_in(body) {
            let token = &body[found];
            if token.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                has_nonzero |= is_nonzero_arith_literal(token);
                continue;
            }
            if !numeric_variables.contains(token) {
                return false;
            }
            has_nonzero = true;
        }
        has_arithmetic = true;
        cursor = end;
    }
    let tail = unquote_shell_word(&operand[cursor..]);
    let tail_without_unit = tail.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(&tail);
    if !tail_without_unit.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') {
        return false;
    }
    has_nonzero |= tail_without_unit.bytes().any(|byte| (b'1'..=b'9').contains(&byte));
    has_arithmetic && has_nonzero
}

static SHELL_FUNCTION_START: Pattern = Pattern::new(r"(?m)^[ \t]*(?:function[ \t]+[A-Za-z_][A-Za-z0-9_]*(?:[ \t]*\(\s*\))?|[A-Za-z_][A-Za-z0-9_]*[ \t]*\(\s*\))[ \t]*\{");

fn mutates_self(expression: &str, name: &str) -> bool {
    let mentions = ARITH_TOKEN.ranges_in(expression).into_iter().any(|found| &expression[found] == name);
    mentions && !is_noop_self_assign(name, expression)
}

fn shell_assignments_in<'text>(unmasked_strings: &'text str, code: &str) -> Vec<(usize, &'text str, &'text str)> {
    let mut rows = Vec::new();
    let code_bytes = code.as_bytes();
    for found in ASSIGNMENT_HEAD.captures_in(code) {
        let name = found.group(1);
        let eq_pos = found.range.end - 1;
        let name_start = eq_pos.saturating_sub(name.len());
        if code_bytes.get(eq_pos) != Some(&b'=') || code.get(name_start..eq_pos) != Some(name) || ASSIGNMENT_PREFIX_KEYWORDS.contains(&name) {
            continue;
        }
        let value_start = found.range.end;
        let value_end = scan_shell_word_from(unmasked_strings, value_start);
        rows.push((found.range.start, &unmasked_strings[name_start..eq_pos], &unmasked_strings[value_start..value_end]));
    }
    rows
}

fn closing_brace_after(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0_usize;
    for (index, &byte) in bytes.iter().enumerate().skip(open) {
        depth += usize::from(byte == b'{');
        if byte == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index + 1;
            }
        }
    }
    bytes.len()
}

fn shell_function_ranges(code: &str) -> Vec<Range<usize>> {
    let bytes = code.as_bytes();
    SHELL_FUNCTION_START.ranges_in(code).into_iter().map(|header| (header.end - 1)..closing_brace_after(bytes, header.end - 1)).collect()
}

struct ScopedShellVars {
    global: HashSet<String>,
    functions: Vec<(Range<usize>, HashSet<String>)>,
}

impl ScopedShellVars {
    fn of(unmasked_strings: &str, code: &str) -> Self {
        let function_ranges = shell_function_ranges(code);
        let assignments = shell_assignments_in(unmasked_strings, code);
        let mut global_names = HashSet::new();
        let mut global_tainted = HashSet::new();
        let mut function_entries: Vec<(HashSet<String>, HashSet<String>)> = vec![(HashSet::new(), HashSet::new()); function_ranges.len()];
        for (offset, name, assigned) in assignments {
            let function_index = function_ranges.iter().position(|range| range.contains(&offset));
            let (names, tainted) = match function_index {
                Some(index) => {
                    let (local_names, local_tainted) = &mut function_entries[index];
                    (local_names, local_tainted)
                }
                None => (&mut global_names, &mut global_tainted),
            };
            if is_nonzero_number(assigned) || is_nonzero_number(&unquote_shell_word(assigned)) {
                names.insert(name.to_owned());
                continue;
            }
            let is_const_arith = extract_arithmetic_body(assigned).is_some_and(|body| !mutates_self(body, name) && is_constant_arithmetic(body, names));
            if is_const_arith || VARIABLE_REFERENCE.captures_in(assigned).first().is_some_and(|found| names.contains(found.group(1))) {
                names.insert(name.to_owned());
                continue;
            }
            tainted.insert(name.to_owned());
        }
        global_names.retain(|name| !global_tainted.contains(name));
        let functions = function_ranges
            .into_iter()
            .zip(function_entries)
            .map(|(range, (mut local_names, local_tainted))| {
                for name in &global_names {
                    local_names.insert(name.clone());
                }
                local_names.retain(|name| !local_tainted.contains(name));
                (range, local_names)
            })
            .collect();
        Self { global: global_names, functions }
    }

    fn at(&self, offset: usize) -> &HashSet<String> {
        self.functions.iter().find(|(range, _)| range.contains(&offset)).map_or(&self.global, |(_, vars)| vars)
    }
}

fn numeric_variables_in(text: &str) -> HashSet<String> {
    ScopedShellVars::of(text, text).global
}

fn is_env_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(left, _)| !left.is_empty() && left.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
}

fn skip_wrapper_flags(words: &[&str], mut index: usize, takes_flag_values: bool) -> usize {
    while index < words.len() && (words[index].starts_with('-') || (!takes_flag_values && is_env_assignment(words[index]))) {
        let is_flag = words[index].starts_with('-');
        index += 1;
        if takes_flag_values && is_flag && index < words.len() && !words[index].starts_with('-') {
            index += 1;
        }
    }
    index
}

fn skip_flag_set(words: &[&str], mut index: usize, value_flags: &[&str], allows_env: bool) -> usize {
    while index < words.len() {
        let word = words[index];
        if word == "--" {
            return index + 1;
        }
        if allows_env && is_env_assignment(word) {
            index += 1;
            continue;
        }
        if !word.starts_with('-') {
            break;
        }
        index += 1;
        if value_flags.contains(&word) && index < words.len() {
            index += 1;
        }
    }
    index
}

fn skip_command_builtin(words: &[&str], mut index: usize) -> Option<usize> {
    while index < words.len() && words[index].starts_with('-') {
        let flag = words[index];
        if flag == "--" {
            return Some(index + 1);
        }
        if flag.contains(['v', 'V']) || flag != "-p" {
            return None;
        }
        index += 1;
    }
    Some(index)
}

fn advance_wrapper(words: &[&str], index: usize, word: &str) -> Option<usize> {
    match word {
        "command" => skip_command_builtin(words, index + 1),
        "time" => Some(skip_flag_set(words, index + 1, &[], false)),
        "exec" => Some(skip_flag_set(words, index + 1, &["-a"], false)),
        "env" => Some(skip_flag_set(words, index + 1, &ENV_VALUE_FLAGS, true)),
        "sudo" => Some(skip_flag_set(words, index + 1, &SUDO_VALUE_FLAGS, true)),
        "stdbuf" => Some(skip_flag_set(words, index + 1, &STDBUF_VALUE_FLAGS, false)),
        _ if SIMPLE_WRAPPERS.contains(&word) => Some(skip_wrapper_flags(words, index + 1, false)),
        "timeout" => {
            let after_flags = skip_wrapper_flags(words, index + 1, true);
            Some(after_flags + usize::from(after_flags < words.len()))
        }
        _ if FLAG_VALUE_WRAPPERS.contains(&word) => Some(skip_wrapper_flags(words, index + 1, true)),
        _ => None,
    }
}

fn starts_a_command(code: &str, start: usize) -> bool {
    if start > 0 && !code.as_bytes()[start - 1].is_ascii_whitespace() && !b";&|({!)\n".contains(&code.as_bytes()[start - 1]) {
        return false;
    }
    let before = words_before(code, start).trim_end_matches([' ', '\t']);
    if start == 0 || before.is_empty() || before.ends_with(['\n', ';', '&', '|', '(', '{', '!', ')']) {
        return true;
    }
    let segment = before.rsplit(['\n', ';', '&', '|', '(', '{']).next().unwrap_or(before).trim();
    let words: Vec<&str> = segment.split_whitespace().collect();
    let mut index = 0;
    while index < words.len() {
        let word = words[index];
        if SHELL_KEYWORDS.contains(&word) || word == "!" || is_env_assignment(word) {
            index += 1;
            continue;
        }
        let Some(next) = advance_wrapper(&words, index, word) else {
            return false;
        };
        index = next;
    }
    true
}

fn is_constant(length: &str, numeric_variables: &HashSet<String>) -> bool {
    let trimmed = length.trim();
    if is_constant_arithmetic_word(trimmed, numeric_variables) {
        return true;
    }
    let Some(token) = LENGTH.captures_in(trimmed).first().map(|found| found.group(1)) else {
        return false;
    };
    if is_nonzero_number(token) {
        return true;
    }
    if let Some(found) = VARIABLE_REFERENCE.captures_in(token).first() {
        return numeric_variables.contains(found.group(1));
    }
    if let Some(found) = DEFAULT_NUMBER.captures_in(token).first() {
        return is_nonzero_number(found.group(1));
    }
    (!token.starts_with('$') || token.starts_with("$'")) && is_nonzero_number(&unquote_shell_word(token))
}

fn is_truncated_arithmetic(operand: &str, was_truncated: bool) -> bool {
    if !was_truncated {
        return false;
    }
    let Some(open) = operand.find("$((") else {
        return false;
    };
    find_balanced_arithmetic_end(operand, open).is_none()
}

fn has_constant_sleep_operand(after: &str, was_truncated: bool, numeric_variables: &HashSet<String>) -> bool {
    let trimmed = after.trim_start_matches([' ', '\t']);
    if trimmed.len() == after.len() {
        return false;
    }
    let mut operands = split_shell_operands(trimmed).into_iter().peekable();
    if operands.peek() == Some(&"--") {
        operands.next();
    }
    let mut is_redirect_target = false;
    for operand in operands {
        if is_redirect_target {
            is_redirect_target = false;
            continue;
        }
        if is_shell_redirection(operand) {
            is_redirect_target = operand.ends_with(['<', '>']);
            continue;
        }
        if is_constant(operand, numeric_variables) || is_truncated_arithmetic(operand, was_truncated) {
            return true;
        }
    }
    false
}

fn obfuscated_sleep_commands_in(text: &str, code: &str, vars: &ScopedShellVars, skipped: &[&std::ops::Range<usize>]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_whitespace() || b";&|()".contains(&bytes[index]) {
            index += 1;
            continue;
        }
        let start = index;
        index = scan_shell_word_end(text, start);
        let token = &text[start..index];
        if !token.contains(['"', '\'', '\\']) || skipped.iter().any(|span| span.contains(&start)) || code.as_bytes().get(start).is_none_or(u8::is_ascii_whitespace) {
            continue;
        }
        let unquoted = unquote_shell_word(token);
        let is_sleep = (unquoted == "sleep" || unquoted.ends_with("/sleep")) && !unquoted.bytes().any(|byte| byte.is_ascii_whitespace());
        let after = text_after(text, index, MAX_LENGTH_BYTES);
        let was_truncated = index + after.len() < text.len();
        if is_sleep && starts_a_command(code, start) && has_constant_sleep_operand(after, was_truncated, vars.at(start)) {
            offsets.push(start);
        }
    }
    offsets
}

fn sleep_commands_in(text: &str, code: &str, vars: &ScopedShellVars, skipped: &[&std::ops::Range<usize>]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let bare = words_in(code, "sleep").map(|start| (start, start + "sleep".len()));
    let pathed = PATH_SLEEP.ranges_in(code).into_iter().map(|range| (range.start, range.end));
    for (start, end) in bare.chain(pathed) {
        if !starts_a_command(code, start) {
            continue;
        }
        let after = text_after(text, end, MAX_LENGTH_BYTES);
        let was_truncated = end + after.len() < text.len();
        if has_constant_sleep_operand(after, was_truncated, vars.at(start)) {
            offsets.push(start);
        }
    }
    offsets.extend(obfuscated_sleep_commands_in(text, code, vars, skipped));
    offsets
}

fn unsignallable_shell_waits(text: &str, code: &str, vars: &ScopedShellVars) -> Vec<usize> {
    let mut offsets = Vec::new();
    for start in words_in(code, "timeout") {
        if !starts_a_command(code, start) {
            continue;
        }
        let slice = text_after(text, start, MAX_SUBCOMMAND_BYTES);
        if TIMEOUT_IDLE.captures_in(slice).first().is_some_and(|found| is_constant(found.group(1), vars.at(start))) {
            offsets.push(start);
        }
    }
    for start in words_in(code, "read") {
        if !starts_a_command(code, start) {
            continue;
        }
        let slice = text_after(text, start, MAX_SUBCOMMAND_BYTES);
        let Some(found) = READ_TIMEOUT.captures_in(slice).into_iter().next() else {
            continue;
        };
        let tail = found.group(1);
        let has_null_input = tail.contains("/dev/null") || tail.contains("<>") || tail.contains("<(:)");
        if has_null_input && READ_TIMEOUT_FLAG.captures_in(tail).first().is_some_and(|flag| is_constant(flag.group(1), vars.at(start))) {
            offsets.push(start);
        }
    }
    offsets
}

pub fn shell_sleeps_in(masked: &MaskedText) -> Vec<usize> {
    let unmasked_strings = masked.code_with_strings();
    let vars = ScopedShellVars::of(&unmasked_strings, &masked.code);
    let multiline_spans: Vec<&std::ops::Range<usize>> = masked.strings().filter(|range| masked.text[(*range).clone()].contains('\n')).collect();
    let mut offsets: BTreeSet<usize> = sleep_commands_in(masked.text, &masked.code, &vars, &multiline_spans).into_iter().collect();
    offsets.extend(unsignallable_shell_waits(masked.text, &masked.code, &vars));
    for found_head in SUBSHELL_HEAD.ranges_in(&masked.code) {
        let start = found_head.start;
        if !starts_a_command(&masked.code, start) {
            continue;
        }
        let slice = text_after(masked.text, start, MAX_SUBCOMMAND_BYTES);
        let Some(found) = SUBSHELL_CALL.captures_in(slice).into_iter().next() else {
            continue;
        };
        let inner = if !found.group(1).is_empty() { found.group(1) } else { found.group(2) };
        let clipped = text_after(inner, 0, MAX_SUBCOMMAND_BYTES);
        let mut combined_vars = vars.at(start).clone();
        combined_vars.extend(numeric_variables_in(clipped));
        let subshell_vars = ScopedShellVars { global: combined_vars, functions: Vec::new() };
        if !sleep_commands_in(clipped, clipped, &subshell_vars, &[]).is_empty() || !unsignallable_shell_waits(clipped, clipped, &subshell_vars).is_empty() {
            offsets.insert(start);
        }
    }
    offsets.into_iter().collect()
}
