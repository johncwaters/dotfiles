use super::lexer::{Heredocs, first_code_offset, quoted_end_word};
use super::masked::Span;
use super::token_ends::{escape_end, spaced_hash_end};
use crate::text::{ceil_boundary, first_word_of, is_word_byte};
use std::collections::HashMap;
use std::ops::Range;

const WORDS_BEFORE_A_CASE: [&str; 4] = ["then", "do", "else", "in"];
const MAX_EXPANSION_BYTES: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Quote,
    Bracket,
    Case,
}

struct ShellReader<'text> {
    text: &'text str,
    open_scopes: Vec<Scope>,
    quote_start: usize,
    heredocs: Heredocs<'text>,
    arithmetic_ends: HashMap<usize, usize>,
    spans: Vec<Span>,
}

fn starts_a_command(text: &str, start: usize) -> bool {
    let before = text[..start].trim_end_matches([' ', '\t']);
    before.is_empty() || before.ends_with(['\n', ';', '&', '|', '(']) || WORDS_BEFORE_A_CASE.iter().any(|word| before.rsplit(|letter: char| !letter.is_alphanumeric()).next() == Some(word))
}

fn is_in_an_expansion(text: &str, start: usize) -> bool {
    let before = &text[ceil_boundary(text, start.saturating_sub(MAX_EXPANSION_BYTES))..start];
    before.rfind("${").is_some_and(|opening| !before[opening..].contains(['}', '\n']))
}

fn ansi_quoted_end(text: &str, start: usize) -> Option<usize> {
    let mut index = start + text[start..].strip_prefix("$'").map(|_| 2)?;
    while index < text.len() {
        let special = index + text[index..].find(['\\', '\''])?;
        if text[special..].starts_with('\'') {
            return Some(special + 1);
        }
        index = escape_end(text, special)?;
    }
    None
}

fn single_quoted_end(text: &str, start: usize) -> Option<usize> {
    let quoted = text[start..].strip_prefix('\'')?;
    quoted.find('\'').map(|length| start + length + 2)
}

fn arithmetic_ends_in(text: &str) -> HashMap<usize, usize> {
    let mut open_brackets = Vec::new();
    let mut arithmetic_ends = HashMap::new();
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'\n' => open_brackets.clear(),
            b'(' => open_brackets.push(index),
            b')' => {
                let doubled = open_brackets.pop().filter(|start| text[*start..].starts_with("((") && text[..index].ends_with(')'));
                arithmetic_ends.extend(doubled.map(|start| (start, index + 1)));
            }
            _ => {}
        }
    }
    arithmetic_ends
}

fn heredoc_end_word(text: &str, start: usize) -> Option<Range<usize>> {
    if !text[start..].starts_with("<<") || text[..start].ends_with('<') {
        return None;
    }
    let after_arrows = start + 2 + usize::from(text[start + 2..].starts_with(['-', '~']));
    let word_start = text.len() - text[after_arrows..].trim_start_matches([' ', '\t']).len();
    if let Some(end_word) = quoted_end_word(text, word_start) {
        return Some(end_word);
    }
    let plain_start = word_start + usize::from(text[word_start..].starts_with('\\'));
    let word = first_word_of(&text[plain_start..]);
    let is_name = !word.is_empty() && !word.starts_with(|letter: char| letter.is_ascii_digit());
    is_name.then(|| plain_start..plain_start + word.len())
}

impl ShellReader<'_> {
    fn open(&mut self, scope: Scope, start: usize) {
        self.open_scopes.push(scope);
        self.quote_start = start;
    }

    fn close(&mut self, start: usize) {
        self.open_scopes.pop();
        self.quote_start = start;
    }

    fn quote_ends(&mut self, end: usize) -> usize {
        self.spans.push(Span { range: self.quote_start..end, is_comment: false });
        end
    }

    fn step_in_quote(&mut self, index: usize) -> usize {
        let rest = &self.text[index..];
        if rest.starts_with('\\') {
            return escape_end(self.text, index).unwrap_or(self.text.len());
        }
        if rest.starts_with("$(") {
            self.open_scopes.push(Scope::Bracket);
            return self.quote_ends(index + 2);
        }
        if rest.starts_with('"') {
            self.open_scopes.pop();
            return self.quote_ends(index + 1);
        }
        index + 1
    }

    fn step_over_word(&mut self, index: usize) -> usize {
        let word = first_word_of(&self.text[index..]);
        let end = index + word.len();
        let opens_a_case = word == "case" && self.text[end..].starts_with([' ', '\t']) && starts_a_command(self.text, index);
        if opens_a_case {
            self.open_scopes.push(Scope::Case);
        }
        let closes_a_case = word == "esac" && !self.text[..index].ends_with(['$', '-']) && !self.text[end..].starts_with('-');
        if closes_a_case && self.open_scopes.last() == Some(&Scope::Case) {
            self.close(index);
        }
        end
    }

    fn masked_end(&self, index: usize) -> Option<(usize, bool)> {
        if self.text[index..].starts_with('#') && !is_in_an_expansion(self.text, index) {
            return spaced_hash_end(self.text, index).map(|end| (end, true));
        }
        let quoted_end = [escape_end, ansi_quoted_end, single_quoted_end].iter().find_map(|end_of| end_of(self.text, index));
        quoted_end.or(self.arithmetic_ends.get(&index).copied()).map(|end| (end, false))
    }

    fn step_over_symbol(&mut self, index: usize) -> usize {
        match self.text.as_bytes()[index] {
            b'"' => self.open(Scope::Quote, index),
            b'(' => self.open(Scope::Bracket, index),
            b')' if self.open_scopes.last() != Some(&Scope::Case) => self.close(index),
            b'\n' => {
                if let Some(range) = self.heredocs.body_from(index) {
                    let end = range.end;
                    self.spans.push(Span { range, is_comment: false });
                    return end;
                }
            }
            _ => {}
        }
        index + 1
    }

    fn step_in_code(&mut self, index: usize) -> usize {
        if is_word_byte(self.text.as_bytes()[index]) {
            return self.step_over_word(index);
        }
        if let Some((end, is_comment)) = self.masked_end(index) {
            self.spans.push(Span { range: index..end, is_comment });
            return end;
        }
        if let Some(end_word) = heredoc_end_word(self.text, index) {
            return self.heredocs.open(end_word);
        }
        self.step_over_symbol(index)
    }

    fn step(&mut self, index: usize) -> usize {
        if !self.text.is_char_boundary(index) {
            return index + 1;
        }
        if self.open_scopes.last() == Some(&Scope::Quote) {
            return self.step_in_quote(index);
        }
        self.step_in_code(index)
    }
}

pub fn spans_in(text: &str) -> Vec<Span> {
    let mut reader = ShellReader { text, open_scopes: Vec::new(), quote_start: 0, heredocs: Heredocs::new(text), arithmetic_ends: arithmetic_ends_in(text), spans: Vec::new() };
    let mut index = first_code_offset(text);
    while index < text.len() {
        index = reader.step(index);
    }
    reader.spans
}
