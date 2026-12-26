use crate::language::Language;
use crate::text::{blanked, is_word_byte};
use std::borrow::Cow;
use std::collections::HashMap;

fn scalar_indicator_index(line: &str) -> Option<usize> {
    line.match_indices(['|', '>']).map(|(index, _)| index).find(|index| {
        let after_header = line[index + 1..].trim_start_matches(|letter: char| letter.is_ascii_digit() || "+-".contains(letter));
        let header_length = line.len() - index - 1 - after_header.len();
        let rest = after_header.trim_start();
        header_length <= 2 && (rest.is_empty() || rest.starts_with('#'))
    })
}

fn lead_of(line: &str) -> &str {
    let after_spaces = line.trim_start_matches(' ');
    let mut rest = after_spaces;
    while let Some(after_dash) = rest.strip_prefix('-').filter(|after| after.starts_with(' ')) {
        rest = after_dash.trim_start_matches(' ');
    }
    &line[..line.len() - rest.len()]
}

fn holds_a_comment(key: &str) -> bool {
    key.match_indices('#').any(|(index, _)| key[..index].chars().next_back().is_none_or(char::is_whitespace))
}

pub fn block_scalar_parent_width(line: &str) -> Option<usize> {
    let indicator_index = scalar_indicator_index(line)?;
    let lead = lead_of(line);
    let key = line.get(lead.len()..indicator_index).unwrap_or_default();
    if holds_a_comment(key) || key.ends_with(|last: char| last != ':' && !last.is_whitespace()) {
        return None;
    }
    let has_only_properties = key.split_whitespace().all(|word| word.starts_with(['!', '&']) || word == "---");
    if !has_only_properties {
        return Some(lead.len() + 1);
    }
    Some(lead.rfind('-').map_or(lead.len(), |dash| dash + 1))
}

fn without_block_scalars(source: &str) -> String {
    let mut parent_width = None;
    let readable = source.split('\n').map(|line| {
        let content = line.trim_start();
        let is_in_scalar = parent_width.is_some_and(|width| content.is_empty() || line.len() - content.len() >= width);
        if is_in_scalar {
            return Cow::Owned(blanked(line));
        }
        parent_width = block_scalar_parent_width(line.trim_end());
        Cow::Borrowed(line)
    });
    readable.collect::<Vec<_>>().join("\n")
}

fn heredoc_words_in(line: &str) -> Vec<&str> {
    let openings = line.match_indices("<<").filter(|(index, _)| !line[..*index].ends_with('<'));
    let words = openings.map(|(index, opening)| {
        let after_opening = &line[index + opening.len()..];
        let word_start = after_opening.strip_prefix('-').unwrap_or(after_opening).trim_start_matches(['"', '\'']);
        &word_start[..word_start.bytes().position(|byte| !is_word_byte(byte)).unwrap_or(word_start.len())]
    });
    words.filter(|word| word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')).collect()
}

fn without_heredocs(source: &str) -> String {
    let last_line_by_text: HashMap<&str, usize> = source.split('\n').enumerate().map(|(number, line)| (line.trim(), number)).collect();
    let mut awaited_end_words: Vec<&str> = Vec::new();
    let mut next_end_word = 0;
    let readable = source.split('\n').enumerate().map(|(number, line)| {
        if let Some(end_word) = awaited_end_words.get(next_end_word) {
            next_end_word += usize::from(line.trim() == *end_word);
            return Cow::Owned(blanked(line));
        }
        if !line.trim_start().starts_with('#') {
            awaited_end_words.extend(heredoc_words_in(line).into_iter().filter(|word| last_line_by_text.get(word).is_some_and(|last| *last > number)));
        }
        Cow::Borrowed(line)
    });
    readable.collect::<Vec<_>>().join("\n")
}

fn without_code_blocks(source: &str) -> String {
    let mut open_fence: Option<&str> = None;
    let readable = source.split('\n').map(|line| {
        let content = line.trim_start().trim_start_matches(['>', ' ']);
        let marker = content.chars().next().filter(|first| "`~".contains(*first)).unwrap_or(' ');
        let fence = &content[..content.len() - content.trim_start_matches(marker).len()];
        let is_inline_code = marker == '`' && content[fence.len()..].contains('`');
        let is_fence = marker != ' ' && fence.len() >= 3 && !is_inline_code;
        let Some(opening) = open_fence else {
            open_fence = is_fence.then_some(fence);
            let is_indented_code = content.starts_with("<!--") && (line.starts_with("    ") || line.starts_with('\t'));
            return if is_fence || is_indented_code { Cow::Owned(blanked(line)) } else { Cow::Borrowed(line) };
        };
        if is_fence && fence.starts_with(opening) && content.trim_end().len() == fence.len() {
            open_fence = None;
        }
        Cow::Owned(blanked(line))
    });
    readable.collect::<Vec<_>>().join("\n")
}

pub fn without_embedded_text(source: &str, language: Language) -> Cow<'_, str> {
    match language {
        Language::Yaml => Cow::Owned(without_block_scalars(source)),
        Language::Dockerfile => Cow::Owned(without_heredocs(source)),
        Language::Markdown | Language::Mdx => Cow::Owned(without_code_blocks(source)),
        _ => Cow::Borrowed(source),
    }
}
