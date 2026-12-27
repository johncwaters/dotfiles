pub mod after_edit;
pub mod checkout;
mod circles;
mod clippy;
pub mod engine;
mod extended_configs;
pub mod growths;
mod leaks;
mod plans;
pub mod rule_check;
pub mod samples;
mod script_case;
pub mod shown;

use crate::deadline;
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::{Language, extension_of, file_name_of, is_test_file};
use crate::linters::commands;
use crate::linters::owners::{blames_the_repositorys_config, config_folder_for, is_ty_environment_error};
use crate::linters::programs::system_python;
use crate::linters::reports::{REJECTED_TYPE_CONFIG_CODE, Row, UNPARSED_CODE, UNSUPPORTED_SHELL_CODE, rows_of};
use crate::linters::rule_data::RuleData;
use crate::linters::{Linter, linted_extension, linters_for};
use crate::memory::lent;
use crate::rules::is_type_aware_code;
use crate::text::read_regular_file;
use checkout::is_a_type_config;
use engine::{Bench, Running, Silence, first_words_of};
use plans::{PlannedRun, has_stale_venv, has_ty_config, is_alias_of_a_linted_file, present, python_runs, run_in, script_runs, ty_targets};
use script_case::LowercaseView;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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
    pub offset: Option<usize>,
    pub outer_offset: Option<usize>,
    pub message: String,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteScope {
    Everything,
    Path(String),
    ExactFile(String),
    TypeAwareIn(String),
    LeakedAnyIn(String),
    TypeErrorsIn(String),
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
            NoteScope::TypeErrorsIn(file_path) => finding.path == *file_path && (is_leaked_any(&finding.code) || leaks::is_compiler_error(&finding.code)),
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

fn is_judged(request: &Request, finding: &Finding, oxlint_limits: &[String]) -> bool {
    let is_blind_to_a_template = finding.linter == Linter::Biome
        && BIOME_RULES_BLIND_TO_TEMPLATES.iter().any(|ending| finding.code.ends_with(ending))
        && extension_of(&finding.path).is_some_and(|extension| COMPONENT_EXTENSIONS.contains(&extension.as_str()));
    let is_an_untyped_test = finding.linter == Linter::RepositoryRuff && finding.code.starts_with(ANNOTATION_CODES) && finding.code != LOOSE_ANNOTATION_CODE && is_test_file(&finding.path);
    let is_owned_by_biome = finding.linter == Linter::Oxlint
        && !is_type_aware_code(&finding.code)
        && !oxlint_limits.iter().any(|limit| finding.code.starts_with(limit))
        && config_folder_for(Linter::Biome, request.root, &finding.path).is_some();
    !is_blind_to_a_template && !is_an_untyped_test && !is_owned_by_biome
}

fn reported_path(root: &Path, run: &PlannedRun, raw_path: &str, lowercase_view: Option<&LowercaseView>) -> String {
    if let Some(view) = lowercase_view.filter(|_| run.linter == Linter::Oxlint) {
        return view.original_path(&path_in(&view.root, raw_path));
    }
    if Path::new(raw_path).is_absolute() {
        return path_in(root, raw_path);
    }
    let relative = path_in(&run.working_directory, raw_path);
    if run.path_prefix.as_os_str().is_empty() {
        return path_in(root, &relative);
    }
    run.path_prefix.join(relative).to_string_lossy().into_owned()
}

fn keep_rows(request: &Request, run: &PlannedRun, rows: Vec<Row>, lowercase_view: Option<&LowercaseView>, answer: &mut Answer) {
    let oxlint_limits = request.rule_data.limit_codes_of(Linter::Oxlint);
    for Row { path, line, offset, outer_offset, code, message } in rows {
        let finding = Finding { linter: run.linter, code, path: reported_path(request.root, run, &path, lowercase_view), line, offset, outer_offset, message };
        match finding.code.as_str() {
            REJECTED_TYPE_CONFIG_CODE => {
                let scope = NoteScope::TypeAwareIn(tsconfig_folder(&finding.path));
                answer.note_about(request, run.linter, scope, &format!("type-aware rules skipped, {}:{line} {}", finding.path, finding.message));
            }
            UNSUPPORTED_SHELL_CODE => answer.note(request, run.linter, Some(&finding.path), &format!("{} is written for a shell it cannot read", finding.path)),
            UNPARSED_CODE if run.linter == Linter::PythonScopes => answer.note(request, run.linter, Some(&finding.path), &finding.message),
            TY_IO_CODE if run.linter == Linter::Ty => {
                let subject = unreadable_path_of(request.root, &finding);
                let words = if finding.path.is_empty() { finding.message.clone() } else { format!("{}: {}", finding.path, finding.message) };
                answer.note_about(request, run.linter, NoteScope::ExactFile(subject), &words);
            }
            RUFF_IO_CODE if matches!(run.linter, Linter::Ruff | Linter::RepositoryRuff) => {
                answer.note_about(request, run.linter, NoteScope::ExactFile(finding.path.clone()), &format!("{}: {}", finding.path, finding.message));
            }
            _ if is_judged(request, &finding, &oxlint_limits) => answer.findings.push(finding),
            _ => {}
        }
    }
}

fn keep_answer(request: &Request, run: &PlannedRun, answered: Result<String, Silence>, lowercase_view: Option<&LowercaseView>, answer: &mut Answer) {
    let output = match answered {
        Ok(output) => output,
        Err(silence) => return answer.keep_silence(request, run.linter, None, silence),
    };
    let Some(rows) = lent(MAX_READING_ADDRESS_BYTES, || rows_of(run.linter, &output)) else {
        return answer.keep_silence(request, run.linter, None, Silence::Crashed(output));
    };
    keep_rows(request, run, rows, lowercase_view, answer);
}

fn without_repeats(findings: Vec<Finding>) -> Vec<Finding> {
    let place_of = |finding: &Finding| (finding.path.clone(), finding.line, finding.code.clone());
    let read_with_our_rules: HashSet<_> = findings.iter().filter(|finding| finding.linter == Linter::Ruff).map(place_of).collect();
    findings.into_iter().filter(|finding| finding.linter != Linter::RepositoryRuff || !read_with_our_rules.contains(&place_of(finding))).collect()
}

fn filter_proven_findings(request: &Request, answer: &mut Answer) {
    let context = leaks::analyze_unresolved(request.root, &answer.findings);
    let mut unjudged_leaks = BTreeSet::new();
    let mut unjudged_packages = BTreeSet::new();
    let mut unjudged_environment = BTreeSet::new();
    let mut proven = Vec::new();
    for finding in std::mem::take(&mut answer.findings) {
        if context.is_proven(&finding) {
            proven.push(finding);
            continue;
        }
        if context.missing_package_paths.contains(&finding.path) && (is_leaked_any(&finding.code) || leaks::is_compiler_error(&finding.code)) {
            unjudged_packages.insert(finding.path);
            continue;
        }
        if leaks::is_compiler_error(&finding.code) && leaks::is_typed_file(&finding.path) && context.whole_file_unresolved.contains(&finding.path) {
            unjudged_environment.insert(finding.path);
            continue;
        }
        if is_leaked_any(&finding.code) && leaks::is_typed_file(&finding.path) && !leaks::is_error_typed(&finding) && context.whole_file_unresolved.contains(&finding.path) {
            unjudged_leaks.insert(finding.path);
        }
    }
    for file_path in unjudged_packages {
        let words = format!("{file_path} has missing packages, so its TypeScript types and leaked any were not judged");
        answer.note_about(request, Linter::Oxlint, NoteScope::TypeErrorsIn(file_path), &words);
    }
    for file_path in unjudged_environment {
        let words = format!("{file_path} has unresolved environment types, so its TypeScript types and leaked any were not judged");
        answer.note_about(request, Linter::Oxlint, NoteScope::TypeErrorsIn(file_path), &words);
    }
    for file_path in unjudged_leaks {
        let words = format!("{file_path} has unresolved types, so its leaked any was not judged");
        answer.note_about(request, Linter::Oxlint, NoteScope::LeakedAnyIn(file_path), &words);
    }
    answer.unresolved_paths = context.whole_file_unresolved;
    answer.findings = without_repeats(proven);
}

fn retry_ty_without_venv(request: &Request, bench: &Bench, python_files: &[String], answered: Result<String, Silence>) -> Result<String, Silence> {
    let Err(Silence::Crashed(ref words)) = answered else {
        return answered;
    };
    if !is_ty_environment_error(words) || has_stale_venv(request.root) {
        return answered;
    }
    let Some(fallback) = system_python() else {
        return answered;
    };
    let targets = ty_targets(request, python_files);
    let Some(run) = run_in(Linter::Ty, commands::ty(request.config_folder, has_ty_config(request.root), Some(&fallback)), &targets, request.root.to_owned(), PathBuf::new()) else {
        return answered;
    };
    started(&run.working_directory, bench, Linter::Ty, run.command).and_then(Running::answer)
}

pub fn judge(request: &Request, bench: &Bench) -> Answer {
    let files = files_by_linter(request);
    let lowercase_view = LowercaseView::for_scripts(request.root, request.build_folder, &files.scripts);
    let mut answer = Answer::default();
    let mut runs = script_runs(request, &files.scripts, files.has_script_manifest, lowercase_view.as_ref());
    runs.extend(python_runs(request, &files.python));
    runs.extend(run_in(Linter::ShellCheck, commands::shellcheck(), &present(request, &files.shell), request.root.to_owned(), PathBuf::new()));
    let mut waiting = Vec::new();
    for mut run in runs {
        let running = started(&run.working_directory, bench, run.linter, run.command.take());
        if request.pace == Pace::AllAtOnce {
            waiting.push((run, running));
            continue;
        }
        let answered = running.and_then(Running::answer);
        let final_answer = if run.linter == Linter::Ty { retry_ty_without_venv(request, bench, &files.python, answered) } else { answered };
        keep_answer(request, &run, final_answer, lowercase_view.as_ref(), &mut answer);
    }
    for (run, running) in waiting {
        let answered = running.and_then(Running::answer);
        let final_answer = if run.linter == Linter::Ty { retry_ty_without_venv(request, bench, &files.python, answered) } else { answered };
        keep_answer(request, &run, final_answer, lowercase_view.as_ref(), &mut answer);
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
    circles::judge(request, deadline::clamped(deadline), is_told, &mut answer);
    answer
}
