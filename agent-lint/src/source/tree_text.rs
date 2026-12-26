use super::masked::Span;
use super::syntax::SyntaxTree;
use crate::language::Language;

const COMMENT_KINDS: [&str; 4] = ["comment", "html_comment", "line_comment", "block_comment"];
const SCRIPT_TEXT_KINDS: [&str; 6] = ["string", "regex", "jsx_text", "string_fragment", "escape_sequence", "`"];
const PYTHON_TEXT_KINDS: [&str; 3] = ["string_start", "string_content", "string_end"];
const RUST_TEXT_KINDS: [&str; 3] = ["string_literal", "raw_string_literal", "char_literal"];
const GO_TEXT_KINDS: [&str; 3] = ["interpreted_string_literal", "raw_string_literal", "rune_literal"];

fn text_kinds_of(language: Language) -> &'static [&'static str] {
    match language {
        Language::Python | Language::Notebook => &PYTHON_TEXT_KINDS,
        Language::Rust => &RUST_TEXT_KINDS,
        Language::Go => &GO_TEXT_KINDS,
        _ => &SCRIPT_TEXT_KINDS,
    }
}

pub fn spans_in(tree: &SyntaxTree, language: Language) -> Vec<Span> {
    let text_kinds = text_kinds_of(language);
    let mut spans: Vec<Span> = Vec::new();
    for place in tree.places() {
        let is_comment = COMMENT_KINDS.contains(&place.kind());
        let is_inside_the_last = spans.last().is_some_and(|last| place.start() < last.range.end);
        if !is_inside_the_last && (is_comment || text_kinds.contains(&place.kind())) {
            spans.push(Span { range: place.range(), is_comment });
        }
    }
    spans
}
