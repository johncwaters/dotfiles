use super::masked::Span;
use super::token_ends::end_of_line;
use super::tokens::{Token, has_heredocs, line_openings, tokens_of};
use crate::language::Language;
use crate::text::is_word_byte;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

pub struct Heredocs<'text> {
    text: &'text str,
    awaited_end_words: Vec<&'text str>,
    lone_words: OnceCell<HashMap<&'text str, Vec<Range<usize>>>>,
}

fn lone_words_in(text: &str) -> HashMap<&str, Vec<Range<usize>>> {
    let mut lone_words: HashMap<&str, Vec<Range<usize>>> = HashMap::new();
    let mut line_start = 0;
    for line in text.split('\n') {
        let word = line.trim_matches([' ', '\t']);
        let word_start = line_start + line.len() - line.trim_start_matches([' ', '\t']).len();
        let line_end = line_start + line.len();
        if !word.is_empty() && word.bytes().all(|byte| is_word_byte(byte) || byte == b'-') {
            lone_words.entry(word).or_default().push(word_start..line_end);
        }
        line_start = line_end + 1;
    }
    lone_words
}

impl<'text> Heredocs<'text> {
    pub fn new(text: &'text str) -> Self {
        Self { text, awaited_end_words: Vec::new(), lone_words: OnceCell::new() }
    }

    pub fn open(&mut self, end_word: Range<usize>) -> usize {
        let is_quoted = self.text[..end_word.start].ends_with(['\'', '"']);
        let after_word = end_word.end + usize::from(is_quoted);
        self.awaited_end_words.push(&self.text[end_word]);
        after_word
    }

    fn end_after(&self, body_start: usize, end_word: &str) -> usize {
        let lone_words = self.lone_words.get_or_init(|| lone_words_in(self.text));
        let candidates = lone_words.get(end_word).map(Vec::as_slice).unwrap_or_default();
        let closing = candidates.get(candidates.partition_point(|candidate| candidate.start < body_start));
        closing.map_or(body_start, |candidate| candidate.end)
    }

    pub fn body_from(&mut self, newline: usize) -> Option<Range<usize>> {
        if self.awaited_end_words.is_empty() {
            return None;
        }
        let end_words = std::mem::take(&mut self.awaited_end_words);
        let body_end = end_words.iter().fold(newline + 1, |body_start, end_word| self.end_after(body_start, end_word));
        Some(newline..body_end)
    }
}

pub fn quoted_end_word(text: &str, start: usize) -> Option<Range<usize>> {
    let quote = text[start..].chars().next().filter(|quote| "'\"".contains(*quote))?;
    let word_start = start + 1;
    let length = text[word_start..].bytes().position(|byte| !is_word_byte(byte) && byte != b'-').unwrap_or(text.len() - word_start);
    (length > 0 && text[word_start + length..].starts_with(quote)).then_some(word_start..word_start + length)
}

fn attached_end_word(text: &str, start: usize) -> Option<Range<usize>> {
    if !text[start..].starts_with("<<") || text[..start].ends_with('<') {
        return None;
    }
    let after_arrows = start + 2;
    let word_start = after_arrows + usize::from(text[after_arrows..].starts_with(['-', '~']));
    if let Some(end_word) = quoted_end_word(text, word_start) {
        return Some(end_word);
    }
    let length = text[word_start..].bytes().position(|byte| !is_word_byte(byte)).unwrap_or(text.len() - word_start);
    let word = &text[word_start..word_start + length];
    let is_constant_name = !word.is_empty() && !word.starts_with(|letter: char| letter.is_ascii_digit()) && !word.contains(|letter: char| letter.is_ascii_lowercase());
    is_constant_name.then_some(word_start..word_start + length)
}

pub fn first_code_offset(text: &str) -> usize {
    if text.starts_with("#!") && !text.starts_with("#![") { end_of_line(text, 0) } else { 0 }
}

fn token_at(text: &str, index: usize, tokens: &[Token]) -> Option<Span> {
    tokens.iter().find_map(|token| match token {
        Token::Comment(end_of) => end_of(text, index).map(|end| Span { range: index..end, is_comment: true }),
        Token::Text(end_of) => end_of(text, index).map(|end| Span { range: index..end, is_comment: false }),
    })
}

fn opens_with(line: &str, opening: &str) -> bool {
    line.eq_ignore_ascii_case(opening.trim_end()) || line.as_bytes().get(..opening.len()).is_some_and(|start| start.eq_ignore_ascii_case(opening.as_bytes()))
}

fn commented_lines(text: &str, openings: &[&str]) -> Vec<Span> {
    let mut line_start = 0;
    let mut spans = Vec::new();
    for line in text.split('\n') {
        let line_end = line_start + line.len();
        let trimmed = line.trim_start();
        if openings.iter().any(|opening| opens_with(trimmed, opening)) {
            spans.push(Span { range: line_end - trimmed.len()..line_end, is_comment: true });
        }
        line_start = line_end + 1;
    }
    spans
}

pub fn spans_in(text: &str, language: Language) -> Vec<Span> {
    let openings = line_openings(language);
    if !openings.is_empty() {
        return commented_lines(text, openings);
    }
    let tokens = tokens_of(language);
    let has_heredocs = has_heredocs(language);
    let mut heredocs = Heredocs::new(text);
    let mut spans = Vec::new();
    let mut index = first_code_offset(text);
    while index < text.len() {
        if !text.is_char_boundary(index) || is_word_byte(text.as_bytes()[index]) {
            index += 1;
            continue;
        }
        let end_word = if has_heredocs { attached_end_word(text, index) } else { None };
        if let Some(word) = end_word {
            index = heredocs.open(word);
            continue;
        }
        let heredoc = if text.as_bytes()[index] == b'\n' { heredocs.body_from(index) } else { None };
        let found = token_at(text, index, tokens).or(heredoc.map(|range| Span { range, is_comment: false }));
        index = found.as_ref().map_or(index + 1, |span| span.range.end);
        spans.extend(found);
    }
    spans
}

pub fn page_markup_in(text: &str) -> Vec<Range<usize>> {
    let is_page_markup = |span: &Span| !span.is_comment && (span.range.start == 0 || text[span.range.start..].starts_with("?>"));
    spans_in(text, Language::Php).into_iter().filter(is_page_markup).map(|span| span.range).collect()
}
