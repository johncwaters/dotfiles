use super::syntax::{Place, SyntaxTree};
use crate::language::Language;
use std::ops::Range;

const MAX_BLOCK_DEPTH: usize = 3;
const MAX_SKIPPED_STRINGS: usize = 8;
const MAX_OUTPUT_LINES: usize = 64;
const EXPECTED_OUTPUT_OPENINGS: [&str; 2] = ["output:", "unordered output:"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Comment,
    ExpectedOutput,
    StrayString,
    DocAttribute,
}

pub struct Comment {
    pub range: Range<usize>,
    pub form: Form,
}

pub struct Commented<'text> {
    pub language: Language,
    pub text: &'text str,
    pub comments: Vec<Comment>,
    pub is_generated: bool,
}

pub struct CommentLine<'text> {
    pub text: &'text str,
    pub is_prose: bool,
}

pub struct Run<'text> {
    pub range: Range<usize>,
    pub lines: Vec<RunLine<'text>>,
    pub form: Form,
}

#[derive(Clone, Copy)]
pub struct RunLine<'text> {
    pub text: &'text str,
    pub is_in_doc_block: bool,
    pub opens_expected_output: bool,
}

impl<'text> Commented<'text> {
    fn lines_of(&self, comment: &Comment) -> impl Iterator<Item = RunLine<'text>> {
        let own_text = &self.text[comment.range.clone()];
        let is_in_doc_block = own_text.starts_with("/**");
        let opens_expected_output = comment.form == Form::ExpectedOutput;
        own_text.trim_end_matches('\n').split('\n').map(move |line| RunLine { text: line.trim(), is_in_doc_block, opens_expected_output })
    }

    fn continues(&self, run: &Run, comment: &Comment) -> bool {
        let gap = &self.text[run.range.end..comment.range.start.max(run.range.end)];
        let is_adjacent = gap.trim_matches([' ', '\t']).is_empty() || gap.trim_matches([' ', '\t']) == "\n";
        is_adjacent && [run.form, comment.form].iter().all(|form| matches!(form, Form::Comment | Form::ExpectedOutput))
    }

    pub fn runs(&self) -> Vec<Run<'text>> {
        let mut runs: Vec<Run> = Vec::new();
        for comment in &self.comments {
            if let Some(run) = runs.last_mut().filter(|run| self.continues(run, comment)) {
                run.range.end = comment.range.end;
                run.lines.extend(self.lines_of(comment));
                continue;
            }
            runs.push(Run { range: comment.range.clone(), lines: self.lines_of(comment).collect(), form: comment.form });
        }
        runs
    }

    pub fn before(&self, run: &Run) -> &'text str {
        &self.text[..run.range.start]
    }

    pub fn after(&self, run: &Run) -> &'text str {
        &self.text[run.range.end..]
    }
}

fn is_in_example_function(place: Place) -> bool {
    let mut holders = std::iter::successors(place.parent(), |holder| holder.parent()).take(MAX_BLOCK_DEPTH);
    let function = holders.find(|holder| holder.kind() == "function_declaration");
    function.and_then(|declaration| declaration.field("name")).is_some_and(|name| name.text().starts_with("Example"))
}

fn is_expected_output(place: Place) -> bool {
    let opening = place.text().trim_start_matches('/').trim_start().get(..20).unwrap_or(place.text()).to_ascii_lowercase();
    let says_output = EXPECTED_OUTPUT_OPENINGS.iter().any(|expected| opening.trim_start_matches(['/', ' ']).starts_with(expected));
    let is_last_in_its_block = place.later_siblings().take(MAX_OUTPUT_LINES).all(|sibling| is_comment(sibling) || sibling.kind() == "}");
    says_output && is_last_in_its_block && is_in_example_function(place)
}

fn holds_a_statement(sibling: Option<Place>) -> bool {
    sibling.is_some_and(|place| place.is_named() && place.kind() != "ERROR")
}

fn is_only_a_string(statement: Place) -> bool {
    let mut children = statement.children().filter(|child| child.is_named() || child.kind() != ";");
    let is_string = children.next().is_some_and(|child| matches!(child.kind(), "string" | "concatenated_string" | "template_string" | "string_literal" | "raw_string_literal"));
    is_string && children.next().is_none()
}

fn is_comment(place: Place) -> bool {
    matches!(place.kind(), "comment" | "hash_bang_line")
}

fn earlier_statement(statement: Place) -> Option<Place> {
    std::iter::successors(statement.previous_sibling(), |sibling| sibling.previous_sibling()).take(MAX_SKIPPED_STRINGS).find(|sibling| !is_comment(*sibling) && sibling.is_named())
}

fn follows_a_field(statement: Place) -> bool {
    let is_in_class = statement.parent().and_then(Place::parent).is_some_and(|holder| holder.kind() == "class_definition");
    is_in_class && earlier_statement(statement).and_then(|earlier| earlier.children().next()).is_some_and(|child| child.kind() == "assignment")
}

fn is_python_docstring(statement: Place) -> bool {
    let is_documented = statement.parent().is_none_or(|block| block.kind() == "module" || block.parent().is_some_and(|holder| matches!(holder.kind(), "function_definition" | "class_definition")));
    let is_first = earlier_statement(statement).is_none();
    (is_documented && is_first) || follows_a_field(statement)
}

fn is_script_directive(statement: Place) -> bool {
    let words = statement.text().trim_end_matches(';').trim_matches(['"', '\'', '`']);
    let is_named_mode = words.strip_prefix("use ").is_some_and(|mode| mode.split(' ').count() <= 3);
    let is_first = earlier_statement(statement).is_none_or(is_only_a_string);
    is_first && (is_named_mode || !words.contains(' ') || words == "background only")
}

fn is_stray_string(statement: Place, language: Language) -> bool {
    if !is_only_a_string(statement) || !(holds_a_statement(statement.next_sibling()) || holds_a_statement(statement.previous_sibling())) {
        return false;
    }
    let is_statement_list = statement.parent().is_some_and(|holder| matches!(holder.kind(), "program" | "statement_block" | "module" | "block"));
    let is_read_by_a_tool = match language {
        Language::Python => is_python_docstring(statement),
        Language::Rust => false,
        _ => is_script_directive(statement),
    };
    is_statement_list && !is_read_by_a_tool
}

fn writes_documentation(attribute: &str) -> bool {
    let names_documentation = ["#[doc", "#![doc", "#[cfg_attr(", "#![cfg_attr("].iter().any(|opening| attribute.starts_with(opening));
    names_documentation
        && attribute.match_indices("doc").any(|(start, word)| {
            let value = attribute[start + word.len()..].trim_start().strip_prefix('=').map(str::trim_start);
            value.is_some_and(|written| written.trim_start_matches(['r', '#']).starts_with('"'))
        })
}

fn form_of(place: Place, language: Language) -> Option<Form> {
    match place.kind() {
        "comment" if language == Language::Go && is_expected_output(place) => Some(Form::ExpectedOutput),
        "comment" | "line_comment" | "block_comment" => Some(Form::Comment),
        "expression_statement" if language != Language::Notebook && is_stray_string(place, language) => Some(Form::StrayString),
        "attribute_item" | "inner_attribute_item" if writes_documentation(place.text()) => Some(Form::DocAttribute),
        _ => None,
    }
}

pub fn comments_in(tree: &SyntaxTree, language: Language) -> Vec<Comment> {
    let is_shebang = |place: Place| place.start() == 0 && place.text().starts_with("#!");
    let found = tree.places().filter(|place| !is_shebang(*place)).filter_map(|place| Some(Comment { range: place.start()..place.start() + place.text().len(), form: form_of(place, language)? }));
    found.collect()
}
