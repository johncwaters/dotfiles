pub mod comments;
pub mod dart;
mod embedded;
mod grammar_gaps;
pub mod lexer;
pub(crate) mod markup;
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

use crate::deadline;
use crate::file_kind::{FileKind, FileKinds};
use crate::growth::Findings;
use crate::language::Language;
use crate::rule::{Check, Report, Rule, WholeFile};
use crate::text::{Lines, plain_text};
use comments::{Comment, Commented, comments_in};
use masked::MaskedText;
use regions::{Host, Region};
use syntax::SyntaxTree;

pub struct Reader {
    host: Host,
    kinds: FileKinds,
}

#[derive(Clone, Default)]
struct Found {
    offsets: Vec<usize>,
    reports: Vec<Report>,
}

struct CodeRead {
    found_by_check: Vec<Found>,
    comments: Vec<Comment>,
}

fn found_in_text(masked: &MaskedText, check: Option<&Check>) -> Found {
    Found { offsets: masked.offsets_of(check), reports: masked.reports_of(check) }
}

fn found_in_tree<'tree>(tree: &'tree SyntaxTree<'tree>, region: &Region, checks: &[Option<&Check>], kinds: &FileKinds) -> Vec<Found> {
    if tree.has_timed_out() {
        return Vec::new();
    }
    let has_text_checks = checks.iter().flatten().any(|check| check.reads_masked_text());
    let masked = has_text_checks.then(|| MaskedText::of(tree.text, tree_text::spans_in(tree, region.language), region.language, kinds));
    if tree.has_timed_out() {
        return Vec::new();
    }
    let found = checks.iter().zip(tree.offsets_by_check(checks)).map(|(check, offsets)| {
        if tree.has_timed_out() {
            return Found::default();
        }
        match (check, &masked) {
            (Some(Check::TreeReports { reports, .. }), _) => Found { offsets, reports: reports(tree) },
            (Some(known), Some(text)) if known.reads_masked_text() => found_in_text(text, Some(known)),
            _ => Found { offsets, reports: Vec::new() },
        }
    });
    found.collect()
}

fn read_code(region: &Region, checks: &[Option<&Check>], kinds: &FileKinds) -> Option<CodeRead> {
    if deadline::is_expired() {
        return None;
    }
    let wants_comments = checks.iter().flatten().any(|check| matches!(check, Check::Comments { .. }));
    if region.text.trim().is_empty() || checks.iter().all(Option::is_none) {
        return Some(CodeRead { found_by_check: vec![Found::default(); checks.len()], comments: Vec::new() });
    }
    let Some(grammar) = region.language.grammar() else {
        let masked = MaskedText::read(&region.text, region.language, kinds).with_scripts(&region.scripts);
        let mut found_by_check = Vec::with_capacity(checks.len());
        for check in checks {
            if deadline::is_expired() {
                return None;
            }
            found_by_check.push(found_in_text(&masked, *check));
        }
        if deadline::is_expired() {
            return None;
        }
        return Some(CodeRead { found_by_check, comments: masked.into_comments() });
    };
    SyntaxTree::read(&region.text, &grammar, kinds, |tree| {
        let found_by_check = found_in_tree(tree, region, checks, kinds);
        let comments = if wants_comments && !tree.has_timed_out() { comments_in(tree, region.language) } else { Vec::new() };
        CodeRead { found_by_check, comments }
    })
}

impl Reader {
    pub fn for_sample(language: Language, code: &str) -> Self {
        Self { host: Host::plain(language), kinds: FileKinds::unnamed().judged_by_its_code(language, code) }
    }

    pub fn for_file(file_path: &str, whole_content: &str) -> Option<Self> {
        let readable = plain_text(whole_content);
        let host = Host::of_file(file_path, &readable)?;
        let kinds = FileKinds::of_path(file_path).judged_by_its_code(host.code_language, &readable);
        Some(Self { host, kinds })
    }

    pub fn has_stopped_driving(&self, before: &str) -> bool {
        let drove = |text: &str| FileKinds::of_path(self.kinds.path()).judged_by_its_code(self.host.code_language, text).include(FileKind::DrivesTheProgram);
        !self.kinds.include(FileKind::DrivesTheProgram) && drove(&plain_text(before))
    }

    pub fn language(&self) -> Language {
        self.host.code_language
    }

    fn findings_in(region: &Region, rules: &[&'static Rule], kinds: &FileKinds) -> Option<Vec<Findings>> {
        let checks: Vec<Option<&Check>> = rules.iter().map(|rule| rule.check_for(region.language).filter(|_| !kinds.include_any_of(rule.skipped_files))).collect();
        let CodeRead { found_by_check, comments } = read_code(region, &checks, kinds)?;
        let lines = Lines::of(&region.text);
        let commented = Commented { language: region.language, text: &region.text, comments, is_generated: kinds.include(FileKind::Generated) };
        let findings = checks.iter().zip(&found_by_check).map(|(check, found)| match check {
            Some(Check::Comments { lines: comment_lines, .. }) => Findings::of_comments(&comment_lines(&commented), region.language),
            _ if found.offsets.is_empty() => Findings::reported(&found.reports, region.language),
            _ => Findings::at(&found.offsets, &lines, region.language),
        });
        Some(findings.collect())
    }

    fn findings_of_the_file(&self, text: &str, rule: &Rule, kinds: &FileKinds) -> Findings {
        let language = self.host.file_language;
        let check = rule.check_for(language).filter(|_| !kinds.include_any_of(rule.skipped_files));
        let Some(Check::FileReports { reports, .. }) = check else {
            return Findings::default();
        };
        Findings::reported(&reports(&WholeFile { path: kinds.path(), text }), language)
    }

    pub fn file_findings_by_rule(&self, text: &str, rules: &[&'static Rule]) -> Option<Vec<Findings>> {
        if deadline::is_expired() {
            return None;
        }
        let readable = plain_text(text);
        let kinds = self.kinds.with_header_of(&readable);
        let mut found = Vec::with_capacity(rules.len());
        for rule in rules {
            if deadline::is_expired() {
                return None;
            }
            found.push(self.findings_of_the_file(&readable, rule, &kinds));
        }
        Some(found)
    }

    pub fn findings_by_rule(&self, text: &str, rules: &[&'static Rule]) -> Option<Vec<Findings>> {
        if deadline::is_expired() {
            return None;
        }
        let readable = plain_text(text);
        let kinds = self.kinds.with_header_of(&readable);
        let mut found: Vec<Findings> = rules.iter().map(|_| Findings::default()).collect();
        for region in self.host.regions_in(&readable)? {
            if deadline::is_expired() {
                return None;
            }
            let found_here = Self::findings_in(&region, rules, &kinds)?;
            found.iter_mut().zip(found_here).for_each(|(findings, more)| findings.absorb(more));
        }
        for (findings, rule) in found.iter_mut().zip(rules) {
            if deadline::is_expired() {
                return None;
            }
            findings.absorb(self.findings_of_the_file(&readable, rule, &kinds));
        }
        Some(found)
    }
}
