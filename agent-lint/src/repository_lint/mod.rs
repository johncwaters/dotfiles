pub mod after_edit;
pub mod checkout;
mod circles;
mod clippy;
pub mod engine;
mod extended_configs;
pub mod growths;
mod leaks;
pub mod rule_check;
pub mod samples;
mod script_case;
pub mod shown;

use crate::judge::MAX_JUDGED_BYTES;
use crate::language::{Language, extension_of, file_name_of, is_test_file};
use crate::linters::commands::{self, Depth};
use crate::linters::owners::{blames_the_repositorys_config, has_its_own_rules};
use crate::linters::reports::{REJECTED_TYPE_CONFIG_CODE, Row, UNPARSED_CODE, UNSUPPORTED_SHELL_CODE, rows_of};
use crate::linters::rule_data::{OXLINT_CONFIG_NAME, RuleData};
use crate::linters::{Linter, linted_extension, linters_for};
use crate::memory::lent;
use crate::rules::is_type_aware_code;
use crate::text::{plain_text, read_regular_file};
use checkout::is_a_type_config;
use engine::{Bench, Running, Silence, first_words_of};
use script_case::LowercaseView;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

pub use leaks::is_leaked_any;

const MAX_NOTE_CHARACTERS: usize = 200;
const MAX_READING_ADDRESS_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const COMPONENT_EXTENSIONS: [&str; 3] = ["astro", "vue", "svelte"];
const BIOME_RULES_BLIND_TO_TEMPLATES: [&str; 4] = ["/noUnusedVariables", "/noUnusedImports", "/useConst", "/useImportType"];
const ANNOTATION_CODES: &str = "ANN";
const LOOSE_ANNOTATION_CODE: &str = "ANN401";
const TY_IO_CODE: &str = "ty(io)";
const RUFF_IO_CODE: &str = "E902";
const PACKAGE_MANIFEST: &str = "package.json";
const CARGO_MANIFEST: &str = "Cargo.toml";

#[derive(Clone, Debug)]
pub struct Finding {
    pub linter: Linter,
    pub code: String,
    pub path: String,
    pub line: usize,
    pub message: String,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteScope {
    Everything,
    Path(String),
    ExactFile(String),
    TypeAwareIn(String),
    LeakedAnyIn(String),
    Advisory,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Note {
    pub linter: Linter,
    pub scope: NoteScope,
    pub words: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    OneAtATime,
    AllAtOnce,
}

pub struct Request<'request> {
    pub root: &'request Path,
    pub files: &'request [String],
    pub whole_folders: Option<&'request [String]>,
    pub compared_roots: &'request [&'request Path],
    pub config_folder: &'request Path,
    pub build_folder: &'request Path,
    pub rule_data: &'request RuleData,
    pub pace: Pace,
}

#[derive(Default)]
pub struct Answer {
    pub findings: Vec<Finding>,
    pub notes: Vec<Note>,
    pub broken: Vec<Note>,
    pub unresolved_paths: HashSet<String>,
}

#[derive(Default)]
struct FilesByLinter {
    scripts: Vec<String>,
    has_script_manifest: bool,
    scripts_without_an_extension: Vec<String>,
    python: Vec<String>,
    shell: Vec<String>,
    rust: Vec<String>,
}

type Run = (Linter, Option<Command>);

pub fn is_under(file_path: &str, folder: &str) -> bool {
    folder == "." || Path::new(file_path).starts_with(folder)
}

impl Note {
    pub fn path(&self) -> Option<&str> {
        match &self.scope {
            NoteScope::Path(subject) => Some(subject.as_str()),
            _ => None,
        }
    }

    pub fn covers(&self, finding: &Finding) -> bool {
        if self.linter != finding.linter {
            return false;
        }
        match &self.scope {
            NoteScope::Everything => true,
            NoteScope::Path(subject) => is_under(&finding.path, subject) || (self.linter == Linter::ImportCircles && finding.message.contains(subject.as_str())),
            NoteScope::ExactFile(file_path) => finding.path == *file_path,
            NoteScope::TypeAwareIn(folder) => is_under(&finding.path, folder) && is_type_aware_code(&finding.code),
            NoteScope::LeakedAnyIn(file_path) => finding.path == *file_path && is_leaked_any(&finding.code),
            NoteScope::Advisory => false,
        }
    }
}

impl Answer {
    fn note_about(&mut self, request: &Request, linter: Linter, scope: NoteScope, words: &str) {
        let root = request.root.to_string_lossy();
        let plain = first_words_of(words).replace(&format!("{root}/"), "").replace(&*root, "");
        self.notes.push(Note { linter, scope, words: plain.chars().take(MAX_NOTE_CHARACTERS).collect() });
    }

    fn note(&mut self, request: &Request, linter: Linter, about: Option<&str>, words: &str) {
        let scope = about.map_or(NoteScope::Everything, |subject| NoteScope::Path(subject.to_owned()));
        self.note_about(request, linter, scope, words);
    }

    fn keep_silence(&mut self, request: &Request, linter: Linter, about: Option<&str>, silence: Silence) {
        match silence {
            Silence::CannotJudge(words) => self.note(request, linter, about, &words),
            Silence::Crashed(words) if blames_the_repositorys_config(linter, &words) => {
                let on_one_line = words.split_whitespace().collect::<Vec<_>>().join(" ");
                self.note(request, linter, about, &on_one_line);
            }
            Silence::Crashed(words) | Silence::Fatal(words) => self.broken.push(Note { linter, scope: NoteScope::Everything, words: first_words_of(&words) }),
        }
    }
}

fn is_alias_of_a_linted_file(path: &Path) -> bool {
    if !path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink()) {
        return false;
    }
    let Ok(resolved) = path.canonicalize() else {
        return false;
    };
    extension_of(&resolved.to_string_lossy()).is_some_and(|extension| extension == "rs" || !linters_for(&extension).is_empty())
}

fn is_present(request: &Request, file_path: &str) -> bool {
    let path = request.root.join(file_path);
    if extension_of(file_path).is_some() { path.is_file() } else { path.is_file() && !is_alias_of_a_linted_file(&path) }
}

fn present(request: &Request, files: &[String]) -> Vec<String> {
    files.iter().filter(|file_path| is_present(request, file_path)).cloned().collect()
}

fn extension_by_content(request: &Request, file_path: &str) -> Option<String> {
    let mut texts = request.compared_roots.iter().map(|root| root.join(file_path)).filter(|path| !is_alias_of_a_linted_file(path)).filter_map(|path| read_regular_file(&path, MAX_JUDGED_BYTES));
    texts.find_map(|text| linted_extension(file_path, Language::of_file(file_path, &text)?, &text))
}

fn is_script_manifest(file_path: &str) -> bool {
    is_a_type_config(file_path) || file_name_of(file_path) == PACKAGE_MANIFEST
}

fn files_by_linter(request: &Request) -> FilesByLinter {
    let mut sorted = FilesByLinter::default();
    for file_path in request.files {
        if file_name_of(file_path) == CARGO_MANIFEST {
            sorted.rust.push(file_path.clone());
            continue;
        }
        if is_script_manifest(file_path) && request.whole_folders.is_some() {
            sorted.has_script_manifest = true;
            continue;
        }
        let Some(extension) = extension_of(file_path).or_else(|| extension_by_content(request, file_path)) else {
            continue;
        };
        let files = match linters_for(&extension) {
            _ if extension == "rs" => &mut sorted.rust,
            [Linter::Oxlint] if extension_of(file_path).is_none() => &mut sorted.scripts_without_an_extension,
            [Linter::Oxlint] => &mut sorted.scripts,
            [Linter::ShellCheck] => &mut sorted.shell,
            [Linter::Ruff, ..] => &mut sorted.python,
            _ => continue,
        };
        files.push(file_path.clone());
    }
    sorted
}

fn targets_of(request: &Request, linter: Linter, changed: &[String]) -> Vec<String> {
    let is_read = |target: &&String| {
        let path = request.root.join(target);
        path.is_dir() || (path.is_file() && extension_of(target).is_some_and(|extension| linters_for(&extension).contains(&linter)))
    };
    let whole = request.whole_folders.unwrap_or_default().iter().filter(is_read).cloned();
    let targets: BTreeSet<String> = whole.chain(present(request, changed)).collect();
    targets.into_iter().collect()
}

fn run_over(linter: Linter, command: Option<Command>, targets: &[String]) -> Option<Run> {
    let with_targets = |mut known: Command| {
        known.args(targets);
        known
    };
    (!targets.is_empty()).then(|| (linter, command.map(with_targets)))
}

fn script_runs(request: &Request, scripts: &[String], has_script_manifest: bool, lowercase_view: Option<&LowercaseView>) -> Vec<Run> {
    if scripts.is_empty() && !has_script_manifest {
        return Vec::new();
    }
    let has_own_rules = has_its_own_rules(Linter::Oxlint, request.root);
    let oxlint = commands::oxlint(&request.config_folder.join(OXLINT_CONFIG_NAME), !has_own_rules, Depth::WithTypes);
    let raw_targets = targets_of(request, Linter::Oxlint, scripts);
    let oxlint_targets = match lowercase_view {
        Some(view) => view.mapped_targets(raw_targets),
        None => raw_targets,
    };
    let limits = run_over(Linter::Oxlint, oxlint, &oxlint_targets);
    let own = (has_own_rules && !scripts.is_empty()).then(|| run_over(Linter::Biome, commands::biome(), &present(request, scripts))).flatten();
    limits.into_iter().chain(own).collect()
}

fn has_ty_config(root: &Path) -> bool {
    root.join("ty.toml").is_file() || read_regular_file(&root.join("pyproject.toml"), MAX_JUDGED_BYTES).is_some_and(|text| plain_text(&text).lines().any(|line| line.starts_with("[tool.ty")))
}

fn python_runs(request: &Request, python: &[String]) -> Vec<Run> {
    if python.is_empty() {
        return Vec::new();
    }
    let rules = &request.rule_data.ruff;
    let has_own_rules = has_its_own_rules(Linter::Ruff, request.root);
    let codes = if has_own_rules { rules.limit_codes.clone() } else { rules.every_code() };
    let files = present(request, python);
    let typed: Vec<String> = python.iter().filter(|file_path| extension_of(file_path).is_some()).cloned().collect();
    let runs = [
        run_over(Linter::Ruff, commands::ruff(rules, &codes), &files),
        run_over(Linter::PythonScopes, commands::python_scopes(), &files),
        has_own_rules.then(|| run_over(Linter::RepositoryRuff, commands::repository_ruff(request.config_folder), &files)).flatten(),
        (!typed.is_empty()).then(|| run_over(Linter::Ty, commands::ty(request.config_folder, has_ty_config(request.root)), &targets_of(request, Linter::Ruff, &typed))).flatten(),
    ];
    runs.into_iter().flatten().collect()
}

fn started(working_directory: &Path, bench: &Bench, linter: Linter, command: Option<Command>) -> Result<Running, Silence> {
    let mut installed = command.ok_or_else(|| Silence::Crashed("it is not installed".to_owned()))?;
    installed.current_dir(working_directory);
    bench.start(linter, installed)
}

fn path_in(root: &Path, reported: &str) -> String {
    let path = Path::new(reported);
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.strip_prefix("./").unwrap_or(relative).to_string_lossy().into_owned()
}

fn tsconfig_folder(file_path: &str) -> String {
    let path = Path::new(file_path);
    if path.is_absolute() {
        return ".".to_owned();
    }
    path.parent().and_then(Path::to_str).filter(|folder| !folder.is_empty()).unwrap_or(".").to_owned()
}

fn unreadable_path_of(root: &Path, finding: &Finding) -> String {
    if !finding.path.is_empty() {
        return finding.path.clone();
    }
    let root_text = root.to_string_lossy();
    let cleaned = finding.message.replace(&format!("{root_text}/"), "").replace(&*root_text, "");
    if let Some((start, end)) = cleaned.find('`').zip(cleaned.rfind('`')).filter(|(start, end)| end > &(start + 1)) {
        return cleaned[start + 1..end].to_owned();
    }
    cleaned
}

fn is_judged(finding: &Finding) -> bool {
    let is_blind_to_a_template = finding.linter == Linter::Biome
        && BIOME_RULES_BLIND_TO_TEMPLATES.iter().any(|ending| finding.code.ends_with(ending))
        && extension_of(&finding.path).is_some_and(|extension| COMPONENT_EXTENSIONS.contains(&extension.as_str()));
    let is_an_untyped_test = finding.linter == Linter::RepositoryRuff && finding.code.starts_with(ANNOTATION_CODES) && finding.code != LOOSE_ANNOTATION_CODE && is_test_file(&finding.path);
    !is_blind_to_a_template && !is_an_untyped_test
}

fn reported_path(root: &Path, linter: Linter, raw_path: &str, lowercase_view: Option<&LowercaseView>) -> String {
    match lowercase_view.filter(|_| linter == Linter::Oxlint) {
        Some(view) => view.original_path(&path_in(&view.root, raw_path)),
        None => path_in(root, raw_path),
    }
}

fn keep_rows(request: &Request, linter: Linter, rows: Vec<Row>, lowercase_view: Option<&LowercaseView>, answer: &mut Answer) {
    for Row { path, line, code, message } in rows {
        let finding = Finding { linter, code, path: reported_path(request.root, linter, &path, lowercase_view), line, message };
        match finding.code.as_str() {
            REJECTED_TYPE_CONFIG_CODE => {
                let scope = NoteScope::TypeAwareIn(tsconfig_folder(&finding.path));
                answer.note_about(request, linter, scope, &format!("type-aware rules skipped, {}:{line} {}", finding.path, finding.message));
            }
            UNSUPPORTED_SHELL_CODE => answer.note(request, linter, Some(&finding.path), &format!("{} is written for a shell it cannot read", finding.path)),
            UNPARSED_CODE if linter == Linter::PythonScopes => answer.note(request, linter, Some(&finding.path), &finding.message),
            TY_IO_CODE if linter == Linter::Ty => {
                let subject = unreadable_path_of(request.root, &finding);
                let words = if finding.path.is_empty() { finding.message.clone() } else { format!("{}: {}", finding.path, finding.message) };
                answer.note_about(request, linter, NoteScope::ExactFile(subject), &words);
            }
            RUFF_IO_CODE if matches!(linter, Linter::Ruff | Linter::RepositoryRuff) => {
                answer.note_about(request, linter, NoteScope::ExactFile(finding.path.clone()), &format!("{}: {}", finding.path, finding.message));
            }
            _ if is_judged(&finding) => answer.findings.push(finding),
            _ => {}
        }
    }
}

fn keep_answer(request: &Request, linter: Linter, answered: Result<String, Silence>, lowercase_view: Option<&LowercaseView>, answer: &mut Answer) {
    let output = match answered {
        Ok(output) => output,
        Err(silence) => return answer.keep_silence(request, linter, None, silence),
    };
    let Some(rows) = lent(MAX_READING_ADDRESS_BYTES, || rows_of(linter, &output)) else {
        return answer.keep_silence(request, linter, None, Silence::Crashed(output));
    };
    keep_rows(request, linter, rows, lowercase_view, answer);
}

fn without_repeats(findings: Vec<Finding>) -> Vec<Finding> {
    let place_of = |finding: &Finding| (finding.path.clone(), finding.line, finding.code.clone());
    let read_with_our_rules: HashSet<_> = findings.iter().filter(|finding| finding.linter == Linter::Ruff).map(place_of).collect();
    findings.into_iter().filter(|finding| finding.linter != Linter::RepositoryRuff || !read_with_our_rules.contains(&place_of(finding))).collect()
}

fn filter_proven_findings(request: &Request, answer: &mut Answer) {
    answer.unresolved_paths = leaks::paths_with_unresolved_types(request.root, &answer.findings);
    let mut unjudged_leaks = BTreeSet::new();
    let mut proven = Vec::new();
    for finding in std::mem::take(&mut answer.findings) {
        if leaks::is_proven(&finding, &answer.unresolved_paths) {
            proven.push(finding);
            continue;
        }
        if is_leaked_any(&finding.code) && leaks::is_typed_file(&finding.path) && !leaks::is_error_typed(&finding) && answer.unresolved_paths.contains(&finding.path) {
            unjudged_leaks.insert(finding.path);
        }
    }
    for file_path in unjudged_leaks {
        let words = format!("{file_path} has missing packages or unresolved types, so its leaked any was not judged");
        answer.note_about(request, Linter::Oxlint, NoteScope::LeakedAnyIn(file_path), &words);
    }
    answer.findings = without_repeats(proven);
}

pub fn judge(request: &Request, bench: &Bench) -> Answer {
    let files = files_by_linter(request);
    let lowercase_view = LowercaseView::for_scripts(request.root, request.build_folder, &files.scripts);
    let mut answer = Answer::default();
    let mut runs = script_runs(request, &files.scripts, files.has_script_manifest, lowercase_view.as_ref());
    runs.extend(python_runs(request, &files.python));
    runs.extend(run_over(Linter::ShellCheck, commands::shellcheck(), &present(request, &files.shell)));
    let mut waiting = Vec::new();
    for (linter, command) in runs {
        let working_directory = lowercase_view.as_ref().filter(|_| linter == Linter::Oxlint).map_or(request.root, |view| view.root.as_path());
        let running = started(working_directory, bench, linter, command);
        if request.pace == Pace::AllAtOnce {
            waiting.push((linter, running));
            continue;
        }
        keep_answer(request, linter, running.and_then(Running::answer), lowercase_view.as_ref(), &mut answer);
    }
    for (linter, running) in waiting {
        keep_answer(request, linter, running.and_then(Running::answer), lowercase_view.as_ref(), &mut answer);
    }
    for file_path in present(request, &files.scripts_without_an_extension) {
        answer.note(request, Linter::Oxlint, Some(&file_path), &format!("{file_path} is a script without an extension, which Oxlint cannot read"));
    }
    clippy::judge(request, bench, &files.rust, &mut answer);
    filter_proven_findings(request, &mut answer);
    answer
}

pub fn circles(request: &Request, deadline: Duration, is_told: impl Fn(&str, usize) -> bool) -> Answer {
    let mut answer = Answer::default();
    circles::judge(request, Instant::now() + deadline, is_told, &mut answer);
    answer
}
