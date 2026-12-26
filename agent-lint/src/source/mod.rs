pub mod lexer;
pub mod markup;
pub mod masked;
pub mod shell;
pub mod syntax;

use crate::generated::has_generated_header;
use crate::growth::Findings;
use crate::language::{Language, extension_of};
use crate::rule::{Check, Rule};
use crate::text::Lines;
use masked::MaskedText;
use std::borrow::Cow;
use syntax::SyntaxTree;

pub struct Reader {
    pub language: Language,
    markup_extension: Option<String>,
}

impl Reader {
    pub fn for_language(language: Language) -> Self {
        Self { language, markup_extension: None }
    }

    pub fn for_file(file_path: &str, whole_content: &str) -> Option<Self> {
        let markup_extension = extension_of(file_path).filter(|extension| markup::is_markup(extension));
        if markup_extension.is_some() {
            return Some(Self { language: markup::script_language(whole_content), markup_extension });
        }
        Some(Self { language: Language::of_file(file_path, whole_content)?, markup_extension })
    }

    fn code_in<'text>(&self, text: &'text str) -> Cow<'text, str> {
        let Some(extension) = &self.markup_extension else {
            return Cow::Borrowed(text);
        };
        if has_generated_header(text) {
            return Cow::Borrowed("");
        }
        Cow::Owned(markup::scripts_in(text, extension))
    }

    fn offsets_by_check(&self, code: &str, checks: &[Option<&Check>]) -> Option<Vec<Vec<usize>>> {
        if code.trim().is_empty() || checks.iter().all(Option::is_none) {
            return Some(vec![Vec::new(); checks.len()]);
        }
        if let Some(grammar) = self.language.grammar() {
            return SyntaxTree::read(code, &grammar, |tree| tree.offsets_by_check(checks));
        }
        let masked = MaskedText::read(code, self.language);
        Some(checks.iter().map(|check| masked.offsets_of(*check)).collect())
    }

    pub fn findings_by_rule(&self, text: &str, rules: &[&'static Rule]) -> Option<Vec<Findings>> {
        let checks: Vec<Option<&Check>> = rules.iter().map(|rule| rule.check_for(self.language)).collect();
        let code = self.code_in(text);
        let lines = Lines::of(&code);
        Some(self.offsets_by_check(&code, &checks)?.iter().map(|offsets| Findings::at(offsets, &lines)).collect())
    }
}
