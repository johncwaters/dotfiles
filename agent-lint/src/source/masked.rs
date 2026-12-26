use super::comments::{Comment, Form};
use super::{lexer, shell};
use crate::file_kind::FileKinds;
use crate::language::Language;
use crate::rule::{Check, Report};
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
    pub file_kinds: &'text FileKinds,
    pub text: &'text str,
    pub code: String,
    pub scripts: &'text [String],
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
    pub fn of(text: &'text str, spans: Vec<Span>, language: Language, file_kinds: &'text FileKinds) -> Self {
        Self { language, file_kinds, text, code: masked(text, &spans, '_'), scripts: &[], spans }
    }

    pub fn with_scripts(mut self, scripts: &'text [String]) -> Self {
        self.scripts = scripts;
        self
    }

    pub fn read(text: &'text str, language: Language, file_kinds: &'text FileKinds) -> Self {
        let spans = if language.is_shell() { shell::spans_in(text) } else { lexer::spans_in(text, language) };
        Self::of(text, spans, language, file_kinds)
    }

    pub fn code_and_comments(&self) -> String {
        masked(self.text, self.spans.iter().filter(|span| !span.is_comment), '_')
    }

    pub fn code_with_strings(&self) -> String {
        masked(self.text, self.spans.iter().filter(|span| span.is_comment), '_')
    }

    pub fn strings(&self) -> impl Iterator<Item = &Range<usize>> {
        self.spans.iter().filter(|span| !span.is_comment).map(|span| &span.range)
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

    pub fn reports_of(&self, check: Option<&Check>) -> Vec<Report> {
        let Some(Check::TextReports { reports, .. }) = check else {
            return Vec::new();
        };
        reports(self)
    }

    pub fn offsets_of(&self, check: Option<&Check>) -> Vec<usize> {
        let Some(Check::Text { offsets, .. }) = check else {
            return Vec::new();
        };
        offsets(self)
    }
}
