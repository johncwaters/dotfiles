use super::checkout::{WorkFolder, link_packages};
use super::engine::Bench;
use super::growths::{compared, growths_by_code, joined};
use super::shown::owned_at;
use super::{Answer, NoteScope, Pace, Request, circles, judge};
use crate::deadline;
use crate::git::{git_answer, listed_paths};
use crate::judge::{FileChange, Losses, MAX_JUDGED_BYTES, RuleGrowth};
use crate::language::extension_of;
use crate::linters::owners::{is_a_linter_config, repository_of};
use crate::linters::rule_data::RuleData;
use crate::linters::{Linter, linters_for};
use crate::rule::{Check, Rule, Stage};
use crate::rules;
use crate::text::read_regular_file;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{create_dir_all, write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LINTER_DEADLINE: Duration = Duration::from_secs(8);
const MAX_DIRTY_TRACKED_BASELINE: usize = 64;

pub struct EditedFile {
    pub read_path: String,
    pub written_path: String,
}

fn needs_the_whole_repository(file_path: &Path) -> bool {
    let extension = extension_of(&file_path.to_string_lossy()).unwrap_or_default();
    linters_for(&extension).iter().any(|linter| [Linter::Oxlint, Linter::Ruff].contains(linter))
}

fn with_a_real_folder(file_path: &Path) -> Option<PathBuf> {
    Some(file_path.parent()?.canonicalize().ok()?.join(file_path.file_name()?))
}

fn path_in(root: &Path, file_path: &Path) -> Option<String> {
    Some(file_path.strip_prefix(root).ok()?.to_str()?.to_owned())
}

fn committed_path(root: &Path, file_path: &str, read_path: Option<&str>) -> Option<Option<String>> {
    git_answer(root, &["rev-parse", "--git-dir"]).ok()?;
    let is_committed = |known: &&str| git_answer(root, &["cat-file", "-e", &format!("HEAD:{known}")]).is_ok();
    Some([Some(file_path), read_path].into_iter().flatten().find(is_committed).map(str::to_owned))
}

fn edits_by_repository(edited: &[EditedFile]) -> BTreeMap<PathBuf, BTreeMap<String, Option<String>>> {
    let mut files_by_repository: BTreeMap<PathBuf, BTreeMap<String, Option<String>>> = BTreeMap::new();
    for EditedFile { read_path, written_path } in edited {
        let Some(written) = Path::new(written_path).canonicalize().ok().filter(|written| needs_the_whole_repository(written)) else {
            continue;
        };
        let Some((root, file_path)) = repository_of(&written).and_then(|root| Some((root, path_in(root, &written)?))) else {
            continue;
        };
        let earlier_path = with_a_real_folder(Path::new(read_path)).and_then(|read| path_in(root, &read));
        let Some(baseline_path) = committed_path(root, &file_path, earlier_path.as_deref()) else {
            continue;
        };
        files_by_repository.entry(root.to_owned()).or_default().insert(file_path, baseline_path);
    }
    files_by_repository
}

fn expanded_ancestors(paths: impl Iterator<Item = PathBuf>) -> BTreeSet<PathBuf> {
    let mut expanded = BTreeSet::new();
    expanded.insert(PathBuf::new());
    for file_path in paths {
        let mut parent = file_path.parent();
        while let Some(folder) = parent {
            expanded.insert(folder.to_owned());
            parent = folder.parent();
        }
    }
    expanded
}

fn mirror_before_folder(root: &Path, before_root: &Path, folder: &Path, expanded: &BTreeSet<PathBuf>, replaced: &BTreeSet<PathBuf>) -> Option<()> {
    create_dir_all(before_root.join(folder)).ok()?;
    for entry in root.join(folder).read_dir().ok()?.flatten() {
        let name = entry.file_name();
        let relative = if folder.as_os_str().is_empty() { PathBuf::from(&name) } else { folder.join(&name) };
        if expanded.contains(&relative) || replaced.contains(&relative) {
            continue;
        }
        let kind = entry.file_type().ok()?;
        if name == "node_modules" && kind.is_dir() {
            link_packages(root, before_root, root.join(&relative), before_root.join(&relative)).ok()?;
            continue;
        }
        if kind.is_file()
            && is_a_linter_config(&name.to_string_lossy())
            && let Some(bytes) = read_regular_file(&root.join(&relative), MAX_JUDGED_BYTES)
        {
            write(before_root.join(&relative), bytes).ok()?;
            continue;
        }
        symlink(root.join(&relative), before_root.join(&relative)).ok()?;
    }
    Some(())
}

fn dirty_tracked_paths(root: &Path) -> Vec<String> {
    git_answer(root, &["diff", "--name-only", "-z", "HEAD"]).map(|output| listed_paths(&output)).unwrap_or_default()
}

fn build_before_tree(root: &Path, work: &WorkFolder, baselines: &BTreeMap<String, Option<String>>) -> Option<(PathBuf, Vec<String>, HashMap<String, String>)> {
    let before_root = work.isolated_slot("before").ok()?;
    let mut replaced = BTreeSet::new();
    let mut earlier_to_written = HashMap::new();
    let mut before_files = Vec::new();
    let mut restore_from_head = BTreeSet::new();
    for (written, baseline) in baselines {
        replaced.insert(PathBuf::from(written));
        if let Some(earlier) = baseline {
            replaced.insert(PathBuf::from(earlier));
            earlier_to_written.insert(earlier.clone(), written.clone());
            before_files.push(earlier.clone());
            restore_from_head.insert(earlier.clone());
        }
    }
    for dirty in dirty_tracked_paths(root).into_iter().take(MAX_DIRTY_TRACKED_BASELINE) {
        if replaced.insert(PathBuf::from(&dirty)) {
            restore_from_head.insert(dirty);
        }
    }
    let expanded = expanded_ancestors(replaced.iter().cloned());
    for folder in &expanded {
        mirror_before_folder(root, &before_root, folder, &expanded, &replaced)?;
    }
    for path in &restore_from_head {
        let Ok(content) = git_answer(root, &["cat-file", "-p", &format!("HEAD:{path}")]) else {
            continue;
        };
        let destination = before_root.join(path);
        create_dir_all(destination.parent()?).ok()?;
        write(&destination, content).ok()?;
    }
    Some((before_root, before_files, earlier_to_written))
}

fn remap_scope(scope: NoteScope, earlier_to_written: &HashMap<String, String>) -> NoteScope {
    let mapped = |path: String| earlier_to_written.get(&path).cloned().unwrap_or(path);
    match scope {
        NoteScope::Everything => NoteScope::Everything,
        NoteScope::Path(path) => NoteScope::Path(mapped(path)),
        NoteScope::ExactFile(path) => NoteScope::ExactFile(mapped(path)),
        NoteScope::LeakedAnyIn(path) => NoteScope::LeakedAnyIn(mapped(path)),
        NoteScope::TypeErrorsIn(path) => NoteScope::TypeErrorsIn(mapped(path)),
        NoteScope::TypeAwareIn(folder) => NoteScope::TypeAwareIn(folder),
        NoteScope::Advisory => NoteScope::Advisory,
    }
}

fn remap_answer(answer: &mut Answer, earlier_to_written: &HashMap<String, String>) {
    for finding in &mut answer.findings {
        if let Some(written) = earlier_to_written.get(&finding.path) {
            finding.path = written.clone();
        }
    }
    for note in &mut answer.notes {
        note.scope = remap_scope(std::mem::replace(&mut note.scope, NoteScope::Everything), earlier_to_written);
    }
    answer.unresolved_paths = answer.unresolved_paths.iter().map(|path| earlier_to_written.get(path).cloned().unwrap_or_else(|| path.clone())).collect();
}

fn promote_broken_to_notes(answer: &mut Answer) {
    for mut note in std::mem::take(&mut answer.broken) {
        note.scope = NoteScope::Everything;
        answer.notes.push(note);
    }
}

fn native_after_edit_growths(root: &Path, baselines: &BTreeMap<String, Option<String>>) -> Vec<RuleGrowth> {
    let after_edit_rules: Vec<&'static Rule> = rules::ALL.iter().copied().filter(|rule| rule.stage == Stage::AfterEdit && rule.checks.iter().any(|check| !matches!(check, Check::Linter(_)))).collect();
    if after_edit_rules.is_empty() {
        return Vec::new();
    }
    let mut growths = Vec::new();
    for (written, baseline) in baselines {
        if deadline::is_expired() {
            break;
        }
        let Some(after_text) = read_regular_file(&root.join(written), MAX_JUDGED_BYTES) else {
            continue;
        };
        let before_text = baseline.as_deref().and_then(|earlier| git_answer(root, &["cat-file", "-p", &format!("HEAD:{earlier}")]).ok()).unwrap_or_default();
        if let Ok(found) = FileChange::whole(written.clone(), before_text, after_text).growths(&after_edit_rules, Losses::Ignored) {
            growths.extend(found);
        }
    }
    growths
}

fn growths_in_repository(root: &Path, baselines: &BTreeMap<String, Option<String>>, rule_data: &RuleData) -> Option<Vec<RuleGrowth>> {
    let work = WorkFolder::create().ok()?;
    rule_data.write_configs_to(&work.path).ok()?;
    let files: Vec<String> = baselines.keys().cloned().collect();
    let after_request = Request { root, files: &files, whole_folders: None, compared_roots: &[root], config_folder: &work.path, build_folder: &work.path, rule_data, pace: Pace::AllAtOnce };
    let bench = Bench::new(&work.path, LINTER_DEADLINE);
    let mut after_lint = judge(&after_request, &bench);
    let mut after_circles = circles(&after_request, LINTER_DEADLINE, |_, _| true);
    let read_here = native_after_edit_growths(root, baselines);
    if after_lint.findings.is_empty() && after_circles.findings.is_empty() && read_here.is_empty() {
        return Some(Vec::new());
    }
    if deadline::is_expired() {
        return None;
    }
    if baselines.values().all(Option::is_none) {
        let after_owned = owned_at(Stage::AfterEdit, root, [after_lint.findings, after_circles.findings].concat());
        return (!deadline::is_expired()).then(|| joined(read_here, growths_by_code(Vec::new(), after_owned)));
    }
    let (before_root, before_files, earlier_to_written) = build_before_tree(root, &work, baselines)?;
    let before_build = work.path.join("before-build");
    create_dir_all(&before_build).ok()?;
    let before_request = Request {
        root: &before_root,
        files: &before_files,
        whole_folders: None,
        compared_roots: &[&before_root, root],
        config_folder: &work.path,
        build_folder: &before_build,
        rule_data,
        pace: Pace::AllAtOnce,
    };
    let mut before_lint = judge(&before_request, &bench);
    let mut before_circles = circles(&before_request, LINTER_DEADLINE, |_, _| true);
    promote_broken_to_notes(&mut before_lint);
    promote_broken_to_notes(&mut after_lint);
    promote_broken_to_notes(&mut before_circles);
    promote_broken_to_notes(&mut after_circles);
    let before_owned_raw = owned_at(Stage::AfterEdit, &before_root, [before_lint.findings.clone(), before_circles.findings.clone()].concat());
    remap_answer(&mut before_lint, &earlier_to_written);
    remap_answer(&mut before_circles, &earlier_to_written);
    let lint_compared = compared(before_lint, after_lint);
    let circle_compared = compared(before_circles, after_circles);
    let kept_before: BTreeSet<(String, usize, String)> = lint_compared.before.iter().chain(&circle_compared.before).map(|finding| (finding.path.clone(), finding.line, finding.code.clone())).collect();
    let mut before_owned = Vec::new();
    for mut owned in before_owned_raw {
        if let Some(written) = earlier_to_written.get(&owned.finding.path) {
            owned.finding.path = written.clone();
        }
        if kept_before.contains(&(owned.finding.path.clone(), owned.finding.line, owned.finding.code.clone())) {
            before_owned.push(owned);
        }
    }
    let after_owned = owned_at(Stage::AfterEdit, root, [lint_compared.after, circle_compared.after].concat());
    (!deadline::is_expired()).then(|| joined(read_here, growths_by_code(before_owned, after_owned)))
}

pub fn growths_after(edited: &[EditedFile]) -> Vec<RuleGrowth> {
    let rule_data = RuleData::built_in();
    let mut growths = Vec::new();
    for (root, baselines) in edits_by_repository(edited) {
        if deadline::is_expired() {
            break;
        }
        growths.extend(growths_in_repository(&root, &baselines, &rule_data).unwrap_or_default());
    }
    growths
}
