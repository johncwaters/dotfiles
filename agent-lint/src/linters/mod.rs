pub mod commands;
pub mod growths;
pub mod kea;
pub mod owners;
pub mod oxlint_filter;
pub mod programs;
pub mod reports;
pub mod rule_data;
mod runs;
mod samples;
mod workspace;

use crate::deadline;
use crate::file_kind::{FileKind, FileKinds};
use crate::judge::{FileChange, MAX_JUDGED_BYTES, RuleGrowth};
use crate::language::{Language, extension_of, file_name_of};
use crate::rule::{Rule, Stage};
use reports::Reading;
use runs::Runs;
use workspace::{Side, Workspace};

pub use owners::codes_no_linter_reports;
pub use samples::{LinterSample, failures_at_a_write, is_linted, linter_samples_of};

const SCRIPT_EXTENSIONS: [&str; 11] = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "astro", "vue", "svelte"];
const SHELL_EXTENSIONS: [&str; 2] = ["sh", "bash"];
const MAX_LINTER_ADDRESS_BYTES: u64 = 3_000_000 * 1024;
const SHEBANG: &str = "#!";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Linter {
    Oxlint,
    Ruff,
    PythonScopes,
    ShellCheck,
    Biome,
    RepositoryRuff,
    Ty,
    Clippy,
    ImportCircles,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    One,
    PastItsLimit,
}

pub struct Linted {
    pub linter: Linter,
    pub codes: &'static [&'static str],
    counts_line: fn(&str) -> bool,
    skipped_files: &'static [FileKind],
    weight: Weight,
    is_second_reading: bool,
    stage: Stage,
}

fn every_line(_: &str) -> bool {
    true
}

impl Linted {
    pub const fn by(linter: Linter, codes: &'static [&'static str]) -> Self {
        Self { linter, codes, counts_line: every_line, skipped_files: &[], weight: Weight::One, is_second_reading: false, stage: Stage::Write }
    }

    pub const fn second_reading_by(linter: Linter, codes: &'static [&'static str]) -> Self {
        Self { is_second_reading: true, ..Self::by(linter, codes) }
    }

    pub const fn on_lines(self, counts_line: fn(&str) -> bool) -> Self {
        Self { counts_line, ..self }
    }

    pub const fn except_in(self, skipped_files: &'static [FileKind]) -> Self {
        Self { skipped_files, ..self }
    }

    pub const fn after_the_edit(self) -> Self {
        Self { stage: Stage::AfterEdit, ..self }
    }

    pub const fn at_the_commit(self) -> Self {
        Self { stage: Stage::Commit, ..self }
    }

    pub const fn measured(self) -> Self {
        Self { weight: Weight::PastItsLimit, ..self }
    }
}

impl Linter {
    pub const ALL: [Self; 9] = [Self::Oxlint, Self::Ruff, Self::PythonScopes, Self::ShellCheck, Self::Biome, Self::RepositoryRuff, Self::Ty, Self::Clippy, Self::ImportCircles];

    pub fn name(self) -> &'static str {
        match self {
            Self::Oxlint => "Oxlint",
            Self::Ruff => "Ruff",
            Self::PythonScopes => "Python scope script",
            Self::ShellCheck => "ShellCheck",
            Self::Biome => "Biome",
            Self::RepositoryRuff => "Ruff with the repository's rules",
            Self::Ty => "ty",
            Self::Clippy => "Clippy",
            Self::ImportCircles => "Import circle scan",
        }
    }

    pub fn max_address_bytes(self) -> u64 {
        match self {
            Self::PythonScopes | Self::ShellCheck | Self::Ruff | Self::RepositoryRuff => MAX_LINTER_ADDRESS_BYTES,
            _ => u64::MAX,
        }
    }

    pub fn languages(self) -> &'static [Language] {
        match self {
            Self::Oxlint | Self::Biome | Self::ImportCircles => &[Language::TypeScript, Language::Tsx],
            Self::Ruff | Self::PythonScopes | Self::RepositoryRuff | Self::Ty => &[Language::Python],
            Self::ShellCheck => &[Language::Shell],
            Self::Clippy => &[Language::Rust],
        }
    }
}

fn extension_named_by(language: Language) -> Option<&'static str> {
    match language {
        Language::Python => Some("py"),
        Language::Shell => Some("sh"),
        Language::Tsx => Some("js"),
        Language::TypeScript => Some("ts"),
        _ => None,
    }
}

fn is_startup_file_of_zsh(file_path: &str, text: &str) -> bool {
    !text.starts_with(SHEBANG) && file_name_of(file_path).trim_start_matches('.').starts_with('z')
}

pub fn linted_extension(file_path: &str, language: Language, text: &str) -> Option<String> {
    let named = extension_of(file_path);
    if named.is_some() {
        return named;
    }
    let is_unreadable = language == Language::Shell && is_startup_file_of_zsh(file_path, text);
    extension_named_by(language).filter(|_| !is_unreadable).map(str::to_owned)
}

pub fn linters_for(extension: &str) -> &'static [Linter] {
    match extension {
        "py" => &[Linter::Ruff, Linter::PythonScopes],
        script if SCRIPT_EXTENSIONS.contains(&script) => &[Linter::Oxlint],
        shell if SHELL_EXTENSIONS.contains(&shell) => &[Linter::ShellCheck],
        _ => &[],
    }
}

pub struct LintedFile<'change> {
    path: &'change str,
    language: Language,
    extension: String,
    kinds: FileKinds,
    before: &'change str,
    after: &'change str,
    linters: &'static [Linter],
}

fn linted_file(change: &FileChange) -> Option<LintedFile<'_>> {
    let [part] = change.parts.as_slice() else {
        return None;
    };
    let (before, after) = (part.before.as_str(), part.after.as_str());
    if !change.is_whole || before == after || after.is_empty() || before.len().max(after.len()) > MAX_JUDGED_BYTES {
        return None;
    }
    let language = Language::of_file(&change.file_path, after)?;
    let extension = linted_extension(&change.file_path, language, after)?;
    let linters = linters_for(&extension);
    let kinds = FileKinds::of_path(&change.file_path).with_header_of(after);
    let is_linted = !linters.is_empty() && !kinds.include(FileKind::Generated);
    is_linted.then_some(LintedFile { path: &change.file_path, language, extension, kinds, before, after, linters })
}

pub struct Linting<'change> {
    files: Vec<LintedFile<'change>>,
    runs: Runs,
    workspace: Workspace,
}

impl<'change> Linting<'change> {
    pub fn start(changes: &'change [FileChange]) -> Option<Self> {
        if deadline::is_expired() {
            return None;
        }
        let files: Vec<LintedFile> = changes.iter().filter_map(linted_file).collect();
        if files.is_empty() {
            return None;
        }
        let workspace = Workspace::create()?;
        for (index, file) in files.iter().enumerate() {
            workspace.keep(Side::Before, index, file)?;
            workspace.keep(Side::After, index, file)?;
        }
        let runs = Runs::start(&workspace, &files)?;
        Some(Self { files, runs, workspace })
    }

    pub fn growths(self, rules: &[&'static Rule]) -> Vec<RuleGrowth> {
        let finished = self.runs.finished(&self.workspace);
        let readings: Vec<Reading> = finished.into_iter().filter_map(|(linter, output)| Reading::of(linter, &output)).collect();
        self.files.iter().enumerate().flat_map(|(index, file)| growths::growths_of(index, file, &readings, rules)).collect()
    }
}
