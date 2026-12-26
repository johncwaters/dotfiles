use crate::file_kind::FileKind;
use crate::language::Language;
use crate::linters::{Linted, Linter};
use crate::source::comments::{CommentLine, Commented};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Write,
    AfterEdit,
    Commit,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::AfterEdit => "after-edit",
            Self::Commit => "commit",
        }
    }
}

pub struct WholeFile<'text> {
    pub path: &'text str,
    pub text: &'text str,
}

#[derive(Clone)]
pub struct Report {
    pub count: usize,
    pub shown: String,
}

pub enum Check {
    Nodes { languages: &'static [Language], node_kinds: &'static [&'static str], counts: fn(Place) -> bool },
    Tree { languages: &'static [Language], offsets: for<'tree> fn(&'tree SyntaxTree<'tree>) -> Vec<usize> },
    Text { languages: &'static [Language], offsets: fn(&MaskedText) -> Vec<usize> },
    Comments { languages: &'static [Language], lines: for<'text> fn(&Commented<'text>) -> Vec<CommentLine<'text>> },
    TreeReports { languages: &'static [Language], reports: for<'tree> fn(&'tree SyntaxTree<'tree>) -> Vec<Report> },
    TextReports { languages: &'static [Language], reports: fn(&MaskedText) -> Vec<Report> },
    FileReports { languages: &'static [Language], reports: fn(&WholeFile) -> Vec<Report> },
    Linter(Linted),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counting {
    NetGrowth,
    NetGrowthOfUndrivenTests,
    EveryNewLine,
}

impl Check {
    pub fn languages(&self) -> &'static [Language] {
        match self {
            Self::Nodes { languages, .. } | Self::Tree { languages, .. } | Self::Text { languages, .. } | Self::Comments { languages, .. } => languages,
            Self::TreeReports { languages, .. } | Self::TextReports { languages, .. } | Self::FileReports { languages, .. } => languages,
            Self::Linter(linted) => linted.linter.languages(),
        }
    }

    pub fn counts_place(&self, place: Place) -> bool {
        match self {
            Self::Nodes { counts, .. } => counts(place),
            _ => false,
        }
    }

    pub fn offsets_in_tree<'tree>(&self, tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
        match self {
            Self::Tree { offsets, .. } => offsets(tree),
            _ => Vec::new(),
        }
    }

    pub fn reads_masked_text(&self) -> bool {
        matches!(self, Self::Text { .. } | Self::TextReports { .. })
    }
}

pub struct Rewrite {
    pub languages: &'static [Language],
    pub refused: &'static str,
    pub write: &'static str,
}

pub struct Passing {
    pub languages: &'static [Language],
    pub code: &'static str,
}

pub struct Counted {
    pub one: &'static str,
    pub many: &'static str,
}

pub struct Rule {
    pub id: &'static str,
    pub stage: Stage,
    pub counting: Counting,
    pub skipped_files: &'static [FileKind],
    pub counted: Counted,
    pub why: &'static str,
    pub instead: &'static str,
    pub checks: &'static [Check],
    pub rewrites: &'static [Rewrite],
    pub passing: &'static [Passing],
}

impl Rule {
    pub fn languages(&self) -> Vec<Language> {
        let mut languages = Vec::new();
        for language in self.checks.iter().flat_map(Check::languages) {
            if !languages.contains(language) {
                languages.push(*language);
            }
        }
        languages
    }

    pub fn check_for(&self, language: Language) -> Option<&Check> {
        self.checks.iter().find(|check| !matches!(check, Check::Linter(_)) && check.languages().contains(&language))
    }

    pub fn follows_the_repository(&self) -> bool {
        self.checks.iter().any(|check| matches!(check, Check::Linter(linted) if linted.linter == Linter::Biome))
    }

    pub fn rewrite_for(&self, language: Language) -> Option<&Rewrite> {
        self.rewrites.iter().find(|rewrite| rewrite.languages.contains(&language))
    }
}
