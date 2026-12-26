use super::comments::{Comment, Form};
use super::{lexer, shell};
use crate::language::Language;
use crate::rule::Check;
use crate::text::filled;
use std::ops::Range;

pub struct Span {
    pub range: Range<usize>,
    pub is_comment: bool,
}

pub struct CodeLine {
    pub start: usize,
    pub code: String,
}

pub struct MaskedText<'text> {
    pub language: Language,
    pub is_test_file: bool,
    pub text: &'text str,
    pub code: String,
    spans: Vec<Span>,
}

fn masked<'span>(text: &str, spans: impl IntoIterator<Item = &'span Span>, string_fill: char) -> String {
    let mut code = String::with_capacity(text.len());
    for span in spans {
        code.push_str(&text[code.len()..span.range.start]);
        code.push_str(&filled(&text[span.range.clone()], if span.is_comment { ' ' } else { string_fill }));
    }
    code.push_str(&text[code.len()..]);
    code
}

impl<'text> MaskedText<'text> {
    pub fn of(text: &'text str, spans: Vec<Span>, language: Language, is_test_file: bool) -> Self {
        Self { language, is_test_file, text, code: masked(text, &spans, '_'), spans }
    }

    pub fn read(text: &'text str, language: Language, is_test_file: bool) -> Self {
        let spans = if language.is_shell() { shell::spans_in(text) } else { lexer::spans_in(text, language) };
        Self::of(text, spans, language, is_test_file)
    }

    pub fn code_and_comments(&self) -> String {
        masked(self.text, self.spans.iter().filter(|span| !span.is_comment), '_')
    }

    pub fn lines_with_code(&self) -> Vec<CodeLine> {
        let mut start = 0;
        let mut lines = Vec::new();
        for code in masked(self.text, &self.spans, ' ').split('\n') {
            if !code.trim().is_empty() {
                lines.push(CodeLine { start, code: code.to_owned() });
            }
            start += code.len() + 1;
        }
        lines
    }

    pub fn into_comments(self) -> Vec<Comment> {
        self.spans.into_iter().filter(|span| span.is_comment).map(|span| Comment { range: span.range, form: Form::Comment }).collect()
    }

    pub fn offsets_of(&self, check: Option<&Check>) -> Vec<usize> {
        let Some(Check::Text { offsets, .. }) = check else {
            return Vec::new();
        };
        offsets(self)
    }
}
