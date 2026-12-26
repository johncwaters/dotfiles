use super::buttons::{Shape, Tag};

const QUOTES: [u8; 3] = *b"\"'`";

enum Ended {
    AtItsEnd(usize),
    AtAnotherTag(usize),
}

fn name_length(text: &str) -> usize {
    if !text.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
        return 0;
    }
    text.bytes().position(|byte| !byte.is_ascii_alphanumeric() && !b"_.:-".contains(&byte)).unwrap_or(text.len())
}

fn attributes_end(text: &str, start: usize) -> Ended {
    let mut open_quote = None;
    let mut brace_depth = 0_usize;
    for (index, byte) in text.bytes().enumerate().skip(start) {
        if let Some(quote) = open_quote {
            open_quote = (byte != quote).then_some(quote);
            continue;
        }
        match byte {
            b'{' => brace_depth += 1,
            b'}' => brace_depth = brace_depth.saturating_sub(1),
            b'<' if brace_depth == 0 => return Ended::AtAnotherTag(index),
            b'>' if brace_depth == 0 => return Ended::AtItsEnd(index),
            _ => open_quote = QUOTES.contains(&byte).then_some(byte),
        }
    }
    Ended::AtAnotherTag(text.len())
}

fn shape_of(is_closing: bool, attributes: &str) -> Shape {
    match (is_closing, attributes.trim_end().ends_with('/')) {
        (true, _) => Shape::Closing,
        (false, true) => Shape::SelfClosing,
        (false, false) => Shape::Opening,
    }
}

pub fn tags_in(markup: &str) -> Vec<Tag<'_>> {
    let mut tags = Vec::new();
    let mut search_start = 0;
    while let Some(start) = markup[search_start..].find('<').map(|length| search_start + length) {
        let is_closing = markup[start + 1..].starts_with('/');
        let name_start = start + 1 + usize::from(is_closing);
        let name_end = name_start + name_length(&markup[name_start..]);
        search_start = name_start;
        if name_end == name_start {
            continue;
        }
        let end = match attributes_end(markup, name_end) {
            Ended::AtItsEnd(end) => end,
            Ended::AtAnotherTag(next) => {
                search_start = next;
                continue;
            }
        };
        let raw_attributes = &markup[name_end..end];
        let shape = shape_of(is_closing, raw_attributes);
        let attributes = match shape {
            Shape::SelfClosing => raw_attributes.trim_end().trim_end_matches('/'),
            Shape::Opening | Shape::Closing => raw_attributes,
        };
        search_start = end + 1;
        tags.push(Tag { range: start..search_start, name: &markup[name_start..name_end], attributes, shape });
    }
    tags
}
