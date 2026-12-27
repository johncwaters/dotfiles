use super::syntax::SyntaxTree;
use super::{embedded, lexer, markup, notebook, workflow_steps};
use crate::deadline;
use crate::file_kind::FileKinds;
use crate::language::{Language, extension_of};
use std::borrow::Cow;

const TEMPLATED_EXTENSIONS: [&str; 2] = ["html", "htm"];
const QUOTED_KINDS: [&str; 2] = ["string", "template_string"];
const BUTTON_SPELLINGS: [&str; 3] = ["utton", "btn", "input"];
const SUBMISSION_TEMPLATES: [&str; 3] = ["issue_template", "pull_request_template", "merge_request_template"];

pub struct Region<'text> {
    pub language: Language,
    pub text: Cow<'text, str>,
    pub scripts: Vec<String>,
}

pub struct Host {
    pub code_language: Language,
    pub file_language: Language,
    is_templated: bool,
}

fn is_submission_template(file_path: &str) -> bool {
    let lowered = file_path.to_ascii_lowercase();
    lowered.split('/').any(|part| SUBMISSION_TEMPLATES.iter().any(|template| part.starts_with(template)))
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.as_bytes().windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn quoted_markup_in(script: &str, language: Language) -> Option<Region<'static>> {
    let may_build_buttons = script.contains('<') && BUTTON_SPELLINGS.iter().any(|spelling| contains_ascii_ignore_case(script, spelling));
    let grammar = language.grammar().filter(|_| may_build_buttons)?;
    let quoted_ranges = SyntaxTree::read(script, &grammar, &FileKinds::unnamed(), |tree| tree.outermost_ranges_of(&QUOTED_KINDS))?;
    Some(Region { language: Language::QuotedMarkup, text: Cow::Owned(markup::only(script, &quoted_ranges)), scripts: Vec::new() })
}

fn regions_inside(text: &str, file_language: Language) -> Vec<Region<'static>> {
    match file_language {
        Language::Php => page_markup_regions(text),
        Language::Yaml => workflow_steps::commands_in(text).into_iter().map(|command| Region { language: Language::WorkflowStep, text: Cow::Owned(command), scripts: Vec::new() }).collect(),
        _ => Vec::new(),
    }
}

fn page_markup_regions(text: &str) -> Vec<Region<'static>> {
    if !text.contains("<?") {
        return Vec::new();
    }
    let page_markup = markup::only(text, &lexer::page_markup_in(text));
    Host { code_language: markup::script_language(&page_markup), file_language: Language::Markup, is_templated: false }.markup_regions(&page_markup)
}

impl Host {
    pub fn plain(language: Language) -> Self {
        Self { code_language: language, file_language: language, is_templated: false }
    }

    pub fn of_file(file_path: &str, whole_content: &str) -> Option<Self> {
        let file_language = Language::of_file(file_path, whole_content)?;
        if file_language == Language::Markdown && is_submission_template(file_path) {
            return None;
        }
        let code_language = if markup::is_markup(file_language) { markup::script_language(whole_content) } else { file_language };
        let is_templated = extension_of(file_path).is_some_and(|extension| TEMPLATED_EXTENSIONS.contains(&extension.as_str()));
        Some(Self { code_language, file_language, is_templated })
    }

    fn markup_regions(&self, text: &str) -> Vec<Region<'static>> {
        let scripts = markup::scripts_in(text, self.file_language, self.is_templated);
        let outside = Region { language: self.file_language, text: Cow::Owned(markup::outside_code(text, self.file_language)), scripts: scripts.clone() };
        let mut shown = vec![outside];
        for script in &scripts {
            if deadline::is_expired() {
                return Vec::new();
            }
            if let Some(region) = quoted_markup_in(script, self.code_language) {
                shown.push(region);
            }
        }
        let code = scripts.into_iter().map(|script| Region { language: self.code_language, text: Cow::Owned(script), scripts: Vec::new() });
        let styles = markup::styles_in(text).into_iter().map(|(language, style)| Region { language, text: Cow::Owned(style), scripts: Vec::new() });
        code.chain(shown).chain(styles).collect()
    }

    pub fn regions_in<'text>(&self, text: &'text str) -> Option<Vec<Region<'text>>> {
        if deadline::is_expired() {
            return None;
        }
        if markup::is_markup(self.file_language) {
            let regions = self.markup_regions(text);
            return (!deadline::is_expired()).then_some(regions);
        }
        if self.file_language == Language::Notebook {
            return notebook::code_in(text).map(|code| vec![Region { language: Language::Notebook, text: Cow::Owned(code), scripts: Vec::new() }]);
        }
        let code = Region { language: self.file_language, text: embedded::without_embedded_text(text, self.file_language), scripts: Vec::new() };
        let regions: Vec<Region<'text>> = std::iter::once(code).chain(regions_inside(text, self.file_language)).collect();
        (!deadline::is_expired()).then_some(regions)
    }
}
