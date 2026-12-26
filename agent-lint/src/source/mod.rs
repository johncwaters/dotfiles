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

use crate::generated::{has_generated_header, is_generated_path};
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
    is_generated_path: bool,
}

struct CodeRead {
    offsets_by_check: Vec<Vec<usize>>,
    comments: Vec<Comment>,
}

fn read_code(region: &Region, checks: &[Option<&Check>]) -> Option<CodeRead> {
    let wants_comments = checks.iter().flatten().any(|check| matches!(check, Check::Comments { .. }));
    if region.text.trim().is_empty() || checks.iter().all(Option::is_none) {
        return Some(CodeRead { offsets_by_check: vec![Vec::new(); checks.len()], comments: Vec::new() });
    }
    let Some(grammar) = region.language.grammar() else {
        let masked = MaskedText::read(&region.text, region.language);
        let offsets_by_check = checks.iter().map(|check| masked.offsets_of(*check)).collect();
        return Some(CodeRead { offsets_by_check, comments: masked.into_comments() });
    };
    SyntaxTree::read(&region.text, &grammar, |tree| CodeRead {
        offsets_by_check: tree.offsets_by_check(checks),
        comments: if wants_comments { comments_in(tree, region.language) } else { Vec::new() },
    })
}

impl Reader {
    pub fn for_language(language: Language) -> Self {
        Self { host: Host::plain(language), is_generated_path: false }
    }

    pub fn for_file(file_path: &str, whole_content: &str) -> Option<Self> {
        Some(Self { host: Host::of_file(file_path, &plain_text(whole_content))?, is_generated_path: is_generated_path(file_path) })
    }

    pub fn language(&self) -> Language {
        self.host.code_language
    }

    fn findings_in(region: &Region, rules: &[&'static Rule], is_generated: bool) -> Option<Vec<Findings>> {
        let checks: Vec<Option<&Check>> = rules.iter().map(|rule| rule.check_for(region.language)).collect();
        let CodeRead { offsets_by_check, comments } = read_code(region, &checks)?;
        let lines = Lines::of(&region.text);
        let commented = Commented { language: region.language, text: &region.text, comments, is_generated };
        let findings = checks.iter().zip(&offsets_by_check).map(|(check, offsets)| match check {
            Some(Check::Comments { lines: comment_lines, .. }) => Findings::of_comments(&comment_lines(&commented), region.language),
            _ => Findings::at(offsets, &lines, region.language),
        });
        Some(findings.collect())
    }

    pub fn findings_by_rule(&self, text: &str, rules: &[&'static Rule]) -> Option<Vec<Findings>> {
        let readable = plain_text(text);
        let is_generated = self.is_generated_path || has_generated_header(&readable);
        let mut found: Vec<Findings> = rules.iter().map(|_| Findings::default()).collect();
        for region in self.host.regions_in(&readable)? {
            let found_here = Self::findings_in(&region, rules, is_generated)?;
            found.iter_mut().zip(found_here).for_each(|(findings, more)| findings.absorb(more));
        }
        Some(found)
    }
}
