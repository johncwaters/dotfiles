pub mod comments;
mod embedded;
mod grammar_gaps;
pub mod lexer;
mod markup;
pub mod masked;
mod notebook;
mod regions;
mod section_ends;
mod shell;
pub mod syntax;
mod token_ends;
mod tokens;
mod tree_text;
mod workflow_steps;

use crate::file_kind::{FileKind, FileKinds};
use crate::growth::Findings;
use crate::language::Language;
use crate::rule::{Check, Rule};
use crate::text::{Lines, plain_text};
use comments::{Comment, Commented, comments_in};
use masked::MaskedText;
use regions::{Host, Region};
use syntax::SyntaxTree;

pub struct Reader {
    host: Host,
    kinds: FileKinds,
}

struct CodeRead {
    offsets_by_check: Vec<Vec<usize>>,
    comments: Vec<Comment>,
}

fn offsets_in_tree<'tree>(tree: &'tree SyntaxTree<'tree>, region: &Region, checks: &[Option<&Check>], kinds: &FileKinds) -> Vec<Vec<usize>> {
    let mut offsets_by_check = tree.offsets_by_check(checks);
    if checks.iter().flatten().any(|check| matches!(check, Check::Text { .. })) {
        let masked = MaskedText::of(tree.text, tree_text::spans_in(tree, region.language), region.language, kinds.include(FileKind::Test));
        offsets_by_check.iter_mut().zip(checks).for_each(|(offsets, check)| offsets.extend(masked.offsets_of(*check)));
    }
    offsets_by_check
}

fn read_code(region: &Region, checks: &[Option<&Check>], kinds: &FileKinds) -> Option<CodeRead> {
    let wants_comments = checks.iter().flatten().any(|check| matches!(check, Check::Comments { .. }));
    if region.text.trim().is_empty() || checks.iter().all(Option::is_none) {
        return Some(CodeRead { offsets_by_check: vec![Vec::new(); checks.len()], comments: Vec::new() });
    }
    let Some(grammar) = region.language.grammar() else {
        let masked = MaskedText::read(&region.text, region.language, kinds.include(FileKind::Test));
        let offsets_by_check = checks.iter().map(|check| masked.offsets_of(*check)).collect();
        return Some(CodeRead { offsets_by_check, comments: masked.into_comments() });
    };
    SyntaxTree::read(&region.text, &grammar, kinds, |tree| CodeRead {
        offsets_by_check: offsets_in_tree(tree, region, checks, kinds),
        comments: if wants_comments { comments_in(tree, region.language) } else { Vec::new() },
    })
}

impl Reader {
    pub fn for_language(language: Language) -> Self {
        Self { host: Host::plain(language), kinds: FileKinds::unnamed() }
    }

    pub fn for_file(file_path: &str, whole_content: &str) -> Option<Self> {
        Some(Self { host: Host::of_file(file_path, &plain_text(whole_content))?, kinds: FileKinds::of_path(file_path) })
    }

    pub fn language(&self) -> Language {
        self.host.code_language
    }

    fn findings_in(region: &Region, rules: &[&'static Rule], kinds: &FileKinds) -> Option<Vec<Findings>> {
        let checks: Vec<Option<&Check>> = rules.iter().map(|rule| rule.check_for(region.language).filter(|_| !kinds.include_any_of(rule.skipped_files))).collect();
        let CodeRead { offsets_by_check, comments } = read_code(region, &checks, kinds)?;
        let lines = Lines::of(&region.text);
        let commented = Commented { language: region.language, text: &region.text, comments, is_generated: kinds.include(FileKind::Generated) };
        let findings = checks.iter().zip(&offsets_by_check).map(|(check, offsets)| match check {
            Some(Check::Comments { lines: comment_lines, .. }) => Findings::of_comments(&comment_lines(&commented), region.language),
            _ => Findings::at(offsets, &lines, region.language),
        });
        Some(findings.collect())
    }

    pub fn findings_by_rule(&self, text: &str, rules: &[&'static Rule]) -> Option<Vec<Findings>> {
        let readable = plain_text(text);
        let kinds = self.kinds.with_header_of(&readable);
        let mut found: Vec<Findings> = rules.iter().map(|_| Findings::default()).collect();
        for region in self.host.regions_in(&readable)? {
            let found_here = Self::findings_in(&region, rules, &kinds)?;
            found.iter_mut().zip(found_here).for_each(|(findings, more)| findings.absorb(more));
        }
        Some(found)
    }
}
