use super::masked::Span;
use crate::language::Language;
use crate::text::{floor_boundary, is_word_byte};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

const URL_SCHEMES: [&str; 6] = ["https:", "http:", "wss:", "ws:", "ftp:", "file:"];
const TRIPLE_QUOTES: [&str; 2] = ["\"\"\"", "'''"];

struct Tokens {
    has_slash_comments: bool,
    line_comment: Option<&'static str>,
    needs_space_before_comment: bool,
    has_triple_quotes: bool,
    has_backticks: bool,
    has_heredocs: bool,
}

const SLASH: Tokens = Tokens { has_slash_comments: true, line_comment: None, needs_space_before_comment: false, has_triple_quotes: true, has_backticks: true, has_heredocs: false };
const PYTHON: Tokens = Tokens { has_slash_comments: false, line_comment: Some("#"), needs_space_before_comment: false, has_triple_quotes: true, has_backticks: false, has_heredocs: false };
const HASH: Tokens = Tokens { has_slash_comments: false, line_comment: Some("#"), needs_space_before_comment: true, has_triple_quotes: true, has_backticks: false, has_heredocs: true };
const DASH: Tokens = Tokens { has_slash_comments: false, line_comment: Some("--"), needs_space_before_comment: false, has_triple_quotes: false, has_backticks: false, has_heredocs: false };

fn tokens_of(language: Language) -> &'static Tokens {
    match language {
        Language::GdScript | Language::Python => &PYTHON,
        Language::Ruby | Language::Perl => &HASH,
        Language::Lua => &DASH,
        _ => &SLASH,
    }
}

pub fn end_of_line(text: &str, start: usize) -> usize {
    text[start..].find('\n').map_or(text.len(), |length| start + length)
}

pub fn escape_end(text: &str, start: usize) -> Option<usize> {
    let escaped = text[start..].strip_prefix('\\')?.chars().next()?;
    Some(start + 1 + escaped.len_utf8())
}

fn quoted_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => return None,
            b'\\' => index = escape_end(text, index)?,
            byte if byte == bytes[start] => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

fn triple_quoted_end(text: &str, start: usize) -> Option<usize> {
    let quotes = TRIPLE_QUOTES.into_iter().find(|quotes| text[start..].starts_with(quotes))?;
    let next_quotes = |from: usize| text[from..].find(quotes).map_or(text.len(), |length| from + length);
    let mut index = start + quotes.len();
    let mut closing_start = next_quotes(index);
    while let Some(length) = text[index..closing_start].find('\\') {
        index = escape_end(text, index + length).unwrap_or(text.len());
        if index > closing_start {
            closing_start = next_quotes(index);
        }
    }
    Some((closing_start + quotes.len()).min(text.len()))
}

fn follows_url_scheme(text: &str, start: usize) -> bool {
    let before = &text[floor_boundary(text, start.saturating_sub(8))..start];
    URL_SCHEMES.iter().any(|scheme| before.strip_suffix(scheme).is_some_and(|earlier| !earlier.bytes().last().is_some_and(is_word_byte)))
}

fn slash_comment_end(text: &str, start: usize) -> Option<usize> {
    if text[start..].starts_with("/*") {
        return Some(text[start + 2..].find("*/").map_or(text.len(), |length| start + length + 4));
    }
    (text[start..].starts_with("//") && !follows_url_scheme(text, start)).then(|| end_of_line(text, start))
}

fn starts_a_word(text: &str, start: usize) -> bool {
    text[..start].chars().next_back().is_none_or(|before| before.is_whitespace() || ";()&|".contains(before))
}

pub fn spaced_hash_end(text: &str, start: usize) -> Option<usize> {
    (text[start..].starts_with('#') && starts_a_word(text, start)).then(|| end_of_line(text, start))
}

impl Tokens {
    fn comment_end(&self, text: &str, start: usize) -> Option<usize> {
        if self.has_slash_comments {
            return slash_comment_end(text, start);
        }
        if self.needs_space_before_comment {
            return spaced_hash_end(text, start);
        }
        text[start..].starts_with(self.line_comment?).then(|| end_of_line(text, start))
    }

    fn string_end(&self, text: &str, start: usize) -> Option<usize> {
        let triple_end = if self.has_triple_quotes { triple_quoted_end(text, start) } else { None };
        if triple_end.is_some() {
            return triple_end;
        }
        match text.as_bytes()[start] {
            b'"' | b'\'' => quoted_end(text, start),
            b'\\' => escape_end(text, start),
            b'`' if self.has_backticks => text[start + 1..].find('`').map(|length| start + length + 2),
            _ => None,
        }
    }
}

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

pub fn spans_in(text: &str, language: Language) -> Vec<Span> {
    let tokens = tokens_of(language);
    let mut heredocs = Heredocs::new(text);
    let mut spans = Vec::new();
    let mut index = first_code_offset(text);
    while index < text.len() {
        if !text.is_char_boundary(index) || is_word_byte(text.as_bytes()[index]) {
            index += 1;
            continue;
        }
        let end_word = if tokens.has_heredocs { attached_end_word(text, index) } else { None };
        if let Some(word) = end_word {
            index = heredocs.open(word);
            continue;
        }
        let comment = tokens.comment_end(text, index).map(|end| Span { range: index..end, is_comment: true });
        let string = || tokens.string_end(text, index).map(|end| Span { range: index..end, is_comment: false });
        let heredoc = if text.as_bytes()[index] == b'\n' { heredocs.body_from(index) } else { None };
        let found = comment.or_else(string).or(heredoc.map(|range| Span { range, is_comment: false }));
        index = found.as_ref().map_or(index + 1, |span| span.range.end);
        spans.extend(found);
    }
    spans
}
