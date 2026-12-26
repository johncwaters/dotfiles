use crate::file_kind::FileKinds;
use crate::language::Language;
use crate::source::masked::MaskedText;

pub struct Source<'text> {
    pub text: &'text str,
    pub code: String,
}

impl<'text> Source<'text> {
    pub fn read(text: &'text str, language: Language) -> Self {
        Self { text, code: MaskedText::read(text, language, &FileKinds::unnamed()).code }
    }

    pub fn is_code_at(&self, offset: usize) -> bool {
        self.text.as_bytes().get(offset) == self.code.as_bytes().get(offset)
    }
}
