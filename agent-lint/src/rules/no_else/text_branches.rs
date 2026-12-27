use crate::source::masked::MaskedText;
use crate::text::{first_word_of, floor_boundary, is_word_at, is_word_byte, words_in};
use std::collections::HashSet;

const BRANCH_WORDS: [&str; 4] = ["else", "elif", "elsif", "elseif"];
const SHELL_BRANCH_WORDS: [&str; 2] = ["else", "elif"];
const SHELL_CLOSING_KEYWORDS: [&str; 3] = ["fi", "done", "esac"];
const LONGEST_LOOK_BACK: usize = 1000;
const LONGEST_BRANCH: usize = 4000;
const LONGEST_DIRECTIVE_GAP: usize = 8;
const WORDS_JOINING_A_VALUE: [&str; 4] = ["or", "and", "xor", "to"];
const WORDS_OPENING_A_BLOCK: [&str; 12] = ["fun", "def", "if", "for", "while", "when", "do", "try", "catch", "init", "class", "object"];

fn is_directive(code: &str, start: usize) -> bool {
    let before = &code[..start];
    let without_gap = before.trim_end_matches([' ', '\t']);
    without_gap.ends_with('#') && before.len() - without_gap.len() <= LONGEST_DIRECTIVE_GAP
}

pub fn branch_offsets(code: &str) -> Vec<usize> {
    let words = BRANCH_WORDS.into_iter().flat_map(|word| words_in(code, word));
    let mut offsets: Vec<usize> = words.filter(|start| !code[..*start].ends_with(['$', '.']) && !is_directive(code, *start)).collect();
    offsets.sort_unstable();
    offsets
}

fn unexpanded_shell_brace_closes(code: &str) -> HashSet<usize> {
    let bytes = code.as_bytes();
    let mut open_is_expanded = Vec::new();
    let mut unexpanded_closes = HashSet::new();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'{' {
            open_is_expanded.push(index > 0 && bytes[index - 1] == b'$');
            continue;
        }
        if byte == b'}' && !open_is_expanded.pop().unwrap_or(false) {
            unexpanded_closes.insert(index);
        }
    }
    unexpanded_closes
}

fn closes_unexpanded_shell_paren(trimmed: &str) -> bool {
    let Some(inner) = trimmed.strip_suffix(')') else {
        return false;
    };
    let bytes = inner.as_bytes();
    let start = bytes.len().saturating_sub(LONGEST_LOOK_BACK);
    let mut depth = 0_usize;
    for position in (start..bytes.len()).rev() {
        if bytes[position] == b'\n' && (position == 0 || bytes[position - 1] != b'\\') {
            return true;
        }
        if bytes[position] == b')' {
            depth += 1;
            continue;
        }
        if bytes[position] == b'(' {
            if depth == 0 {
                return position == 0 || bytes[position - 1] != b'$';
            }
            depth -= 1;
        }
    }
    true
}

fn is_shell_command_boundary(before: &str, unexpanded_braces: &HashSet<usize>) -> bool {
    let trimmed = before.trim_end_matches([' ', '\t']);
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.ends_with('\n') {
        return !trimmed.ends_with("\\\n");
    }
    if trimmed.ends_with([';', '&']) || closes_unexpanded_shell_paren(trimmed) {
        return true;
    }
    if let Some(inner) = trimmed.strip_suffix('}') {
        return inner.trim_end_matches([' ', '\t']).ends_with([';', '&', '\n']) && unexpanded_braces.contains(&(trimmed.len() - 1));
    }
    let last_word = trimmed.rsplit(|letter: char| !is_word_byte(letter as u8)).next().unwrap_or_default();
    let word_start = trimmed.len().saturating_sub(last_word.len());
    SHELL_CLOSING_KEYWORDS.contains(&last_word) && is_word_at(trimmed, word_start, last_word) && !trimmed[..word_start].ends_with(['$', '.', '-', '/'])
}

fn is_shell_branch_keyword(code: &str, offset: usize, unexpanded_braces: &HashSet<usize>) -> bool {
    let before = &code[..offset];
    if before.ends_with(['$', '.', '-', '/']) || is_directive(code, offset) || !is_shell_command_boundary(before, unexpanded_braces) {
        return false;
    }
    let word_len = first_word_of(&code[offset..]).len();
    let after = code[offset + word_len..].trim_start_matches([' ', '\t']);
    !after.starts_with([')', '|', '='])
}

pub fn shell_branches(masked: &MaskedText) -> Vec<usize> {
    let candidates: Vec<usize> = SHELL_BRANCH_WORDS.into_iter().flat_map(|word| words_in(&masked.code, word)).collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let unexpanded_braces = if masked.code.contains('}') { unexpanded_shell_brace_closes(&masked.code) } else { HashSet::new() };
    let mut offsets: Vec<usize> = candidates.into_iter().filter(|start| is_shell_branch_keyword(&masked.code, *start, &unexpanded_braces)).collect();
    offsets.sort_unstable();
    offsets
}

pub fn every_branch(masked: &MaskedText) -> Vec<usize> {
    branch_offsets(&masked.code)
}

fn code_before(code: &str, offset: usize) -> &str {
    &code[floor_boundary(code, offset.saturating_sub(LONGEST_LOOK_BACK))..offset]
}

fn after_branch(code: &str, offset: usize) -> &str {
    code[offset + first_word_of(&code[offset..]).len()..].trim_start()
}

fn enclosing_bracket_before(code: &str, offset: usize) -> Option<u8> {
    let mut depth = 0;
    for byte in code_before(code, offset).bytes().rev() {
        match byte {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return Some(byte),
            b'(' | b'[' | b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn owning_if_before(code: &str, offset: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut depth = 0;
    for position in (offset.saturating_sub(LONGEST_BRANCH)..offset).rev() {
        match bytes[position] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return None,
            b'(' | b'[' | b'{' => depth -= 1,
            b'i' if depth == 0 && is_word_at(code, position, "if") && !code[..position].ends_with(['$', '.']) => return Some(position),
            _ => {}
        }
    }
    None
}

fn is_value_position(leading: &str) -> bool {
    if leading.ends_with(['=', '(', ',', '+', '*', '/', '%', '&', '|', '<', ':', '-']) || leading.ends_with("->") {
        return true;
    }
    let last_word = leading.rsplit(|letter: char| !(letter.is_ascii_alphanumeric() || "_@".contains(letter))).next().unwrap_or_default();
    let before_word = &leading[..leading.len() - last_word.len()];
    let is_infix = WORDS_JOINING_A_VALUE.contains(&last_word) && before_word.trim_end().bytes().last().is_some_and(is_word_byte);
    last_word == "return" || last_word.starts_with("return@") || is_infix
}

fn opens_a_lambda(leading: &str) -> bool {
    let line = leading.rsplit('\n').next().unwrap_or_default();
    let Some(head) = line.strip_suffix('{') else {
        return false;
    };
    let has_callee = head.trim_end().ends_with(|letter: char| letter.is_ascii_alphanumeric() || "_)>".contains(letter));
    has_callee && !WORDS_OPENING_A_BLOCK.iter().any(|word| words_in(head, word).next().is_some())
}

fn is_value_branch(code: &str, offset: usize) -> bool {
    let following = after_branch(code, offset);
    if following.starts_with("->") {
        return true;
    }
    let Some(owner) = owning_if_before(code, offset).filter(|_| first_word_of(following) != "if") else {
        return false;
    };
    let leading = code_before(code, owner).trim_end();
    is_value_position(leading) || opens_a_lambda(leading)
}

fn is_collection_branch(code: &str, offset: usize) -> bool {
    let is_inside_a_list = enclosing_bracket_before(code, offset) == Some(b'[') || after_branch(code, offset).starts_with("...");
    is_inside_a_list || !code_before(code, offset).trim_end().ends_with(['}', ';'])
}

fn is_guard_branch(code: &str, offset: usize) -> bool {
    let before = code_before(code, offset);
    let last_guard = words_in(before, "guard").next_back();
    last_guard.is_some_and(|guard| words_in(before, "else").next_back().is_none_or(|branch| branch < guard))
}

fn branches_except(masked: &MaskedText, is_exempt: fn(&str, usize) -> bool) -> Vec<usize> {
    let mut offsets = every_branch(masked);
    offsets.retain(|offset| !is_exempt(&masked.code, *offset));
    offsets
}

pub fn outside_a_guard(masked: &MaskedText) -> Vec<usize> {
    branches_except(masked, is_guard_branch)
}

pub fn outside_a_value(masked: &MaskedText) -> Vec<usize> {
    branches_except(masked, is_value_branch)
}

pub fn outside_a_collection(masked: &MaskedText) -> Vec<usize> {
    branches_except(masked, is_collection_branch)
}
