use super::checkout::is_stale_venv;
use super::script_case::LowercaseView;
use super::{Pace, Request};
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::extension_of;
use crate::linters::commands::{self, Depth};
use crate::linters::owners::{config_folder_for, has_its_own_rules};
use crate::linters::programs::system_python;
use crate::linters::rule_data::{OXLINT_CONFIG_NAME, OXLINT_DEFAULTS_CONFIG_NAME};
use crate::linters::{Linter, linters_for};
use crate::text::{plain_text, read_regular_file};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_SIBLING_SCRIPTS: usize = 128;
const MAX_VISITED_DIRS: usize = 512;
const SKIPPED_DIRS: [&str; 5] = [".git", "node_modules", "dist", "build", "target"];

pub struct PlannedRun {
    pub linter: Linter,
    pub command: Option<Command>,
    pub working_directory: PathBuf,
    pub path_prefix: PathBuf,
}

pub fn is_alias_of_a_linted_file(path: &Path) -> bool {
    if !path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink()) {
        return false;
    }
    let Ok(resolved) = path.canonicalize() else {
        return false;
    };
    extension_of(&resolved.to_string_lossy()).is_some_and(|extension| extension == "rs" || !linters_for(&extension).is_empty())
}

pub fn is_present(request: &Request, file_path: &str) -> bool {
    let path = request.root.join(file_path);
    if extension_of(file_path).is_some() { path.is_file() } else { path.is_file() && !is_alias_of_a_linted_file(&path) }
}

pub fn present(request: &Request, files: &[String]) -> Vec<String> {
    files.iter().filter(|file_path| is_present(request, file_path)).cloned().collect()
}

pub fn targets_of(request: &Request, linter: Linter, changed: &[String]) -> Vec<String> {
    let is_read = |target: &&String| {
        let path = request.root.join(target);
        path.is_dir() || (path.is_file() && extension_of(target).is_some_and(|extension| linters_for(&extension).contains(&linter)))
    };
    let whole = request.whole_folders.unwrap_or_default().iter().filter(is_read).cloned();
    let targets: BTreeSet<String> = whole.chain(present(request, changed)).collect();
    targets.into_iter().collect()
}

pub fn run_in(linter: Linter, command: Option<Command>, targets: &[String], working_directory: PathBuf, path_prefix: PathBuf) -> Option<PlannedRun> {
    let with_targets = |mut known: Command| {
        known.args(targets);
        known
    };
    (!targets.is_empty()).then(|| PlannedRun { linter, command: command.map(with_targets), working_directory, path_prefix })
}

fn nearest_tsconfig_dir(root: &Path, file_path: &str) -> Option<PathBuf> {
    let full = root.join(file_path);
    full.parent()?.ancestors().take_while(|folder| folder.starts_with(root)).find(|folder| folder.join("tsconfig.json").is_file()).map(Path::to_owned)
}

fn is_regular_in_all_roots(relative: &Path, compared_roots: &[&Path]) -> bool {
    compared_roots.iter().all(|other| other.join(relative).symlink_metadata().is_ok_and(|meta| meta.file_type().is_file()))
}

fn collect_entry(request: &Request, entry: std::fs::DirEntry, pending: &mut Vec<PathBuf>, excluded: &BTreeSet<String>, collected: &mut BTreeSet<String>) {
    let Ok(kind) = entry.file_type() else {
        return;
    };
    if kind.is_symlink() {
        return;
    }
    let path = entry.path();
    let name = entry.file_name();
    if kind.is_dir() {
        if !SKIPPED_DIRS.iter().any(|skip| name == *skip) {
            pending.push(path);
        }
        return;
    }
    let is_typed = kind.is_file() && extension_of(&path.to_string_lossy()).is_some_and(|ext| matches!(ext.as_str(), "ts" | "tsx" | "mts" | "cts"));
    if is_typed && let Ok(relative) = path.strip_prefix(request.root) {
        let text = relative.to_string_lossy().into_owned();
        if !excluded.contains(&text) && is_regular_in_all_roots(relative, request.compared_roots) {
            collected.insert(text);
        }
    }
}

fn sibling_scripts_in(request: &Request, folder: &Path, excluded: &BTreeSet<String>, collected: &mut BTreeSet<String>) {
    let mut pending = vec![folder.to_owned()];
    let mut visited_dirs = 0_usize;
    while let Some(current) = pending.pop() {
        if visited_dirs >= MAX_VISITED_DIRS || collected.len() >= MAX_SIBLING_SCRIPTS {
            return;
        }
        visited_dirs += 1;
        let mut entries: Vec<std::fs::DirEntry> = current.read_dir().into_iter().flatten().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            if collected.len() >= MAX_SIBLING_SCRIPTS {
                return;
            }
            collect_entry(request, entry, &mut pending, excluded, collected);
        }
    }
}

fn grouped_by_config_folder(linter: Linter, root: &Path, files: &[String]) -> (BTreeMap<PathBuf, Vec<String>>, Vec<String>) {
    let mut by_folder: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let mut unconfigured = Vec::new();
    for file_path in files {
        match config_folder_for(linter, root, file_path) {
            Some(folder) => {
                let relative = root.join(file_path).strip_prefix(&folder).unwrap_or(Path::new(file_path)).to_string_lossy().into_owned();
                by_folder.entry(folder).or_default().push(relative);
            }
            None => unconfigured.push(file_path.clone()),
        }
    }
    (by_folder, unconfigured)
}

pub fn script_runs(request: &Request, scripts: &[String], has_script_manifest: bool, lowercase_view: Option<&LowercaseView>) -> Vec<PlannedRun> {
    if scripts.is_empty() && !has_script_manifest {
        return Vec::new();
    }
    let has_root_own = has_its_own_rules(Linter::Oxlint, request.root);
    let config_name = if has_root_own { OXLINT_CONFIG_NAME } else { OXLINT_DEFAULTS_CONFIG_NAME };
    let oxlint = commands::oxlint(&request.config_folder.join(config_name), Depth::WithTypes);
    let mut raw_set: BTreeSet<String> = targets_of(request, Linter::Oxlint, scripts).into_iter().collect();
    if request.whole_folders.is_none() && request.pace == Pace::OneAtATime {
        let excluded: BTreeSet<String> = request.files.iter().cloned().collect();
        let mut siblings = BTreeSet::new();
        let dirs: BTreeSet<PathBuf> = scripts.iter().filter_map(|file_path| nearest_tsconfig_dir(request.root, file_path)).collect();
        for folder in dirs {
            sibling_scripts_in(request, &folder, &excluded, &mut siblings);
        }
        raw_set.extend(siblings);
    }
    let raw_targets: Vec<String> = raw_set.into_iter().collect();
    let (oxlint_targets, oxlint_cwd) = match lowercase_view {
        Some(view) => (view.mapped_targets(raw_targets), view.root.clone()),
        None => (raw_targets, request.root.to_owned()),
    };
    let mut runs = Vec::new();
    runs.extend(run_in(Linter::Oxlint, oxlint, &oxlint_targets, oxlint_cwd, PathBuf::new()));
    let present_scripts = present(request, scripts);
    let (biome_groups, _) = grouped_by_config_folder(Linter::Biome, request.root, &present_scripts);
    for (folder, group_files) in biome_groups {
        let prefix = folder.strip_prefix(request.root).unwrap_or(Path::new("")).to_owned();
        runs.extend(run_in(Linter::Biome, commands::biome(), &group_files, folder, prefix));
    }
    runs
}

pub fn has_ty_config(root: &Path) -> bool {
    root.join("ty.toml").is_file() || read_regular_file(&root.join("pyproject.toml"), MAX_JUDGED_BYTES).is_some_and(|text| plain_text(&text).lines().any(|line| line.starts_with("[tool.ty")))
}

pub fn has_stale_venv(root: &Path) -> bool {
    [".venv", "venv"].iter().any(|name| is_stale_venv(&root.join(name)))
}

pub fn ty_targets(request: &Request, python: &[String]) -> Vec<String> {
    let typed: Vec<String> = python.iter().filter(|file_path| extension_of(file_path).is_some()).cloned().collect();
    if typed.is_empty() { Vec::new() } else { targets_of(request, Linter::Ruff, &typed) }
}

pub fn python_runs(request: &Request, python: &[String]) -> Vec<PlannedRun> {
    if python.is_empty() {
        return Vec::new();
    }
    let rules = &request.rule_data.ruff;
    let files = present(request, python);
    let (ruff_groups, default_files) = grouped_by_config_folder(Linter::Ruff, request.root, &files);
    let own_files: Vec<String> = files.iter().filter(|file_path| config_folder_for(Linter::Ruff, request.root, file_path).is_some()).cloned().collect();
    let fallback_python = has_stale_venv(request.root).then(system_python).flatten();
    let ty_files = ty_targets(request, python);
    let root = request.root.to_owned();
    let mut runs = Vec::new();
    runs.extend(run_in(Linter::Ruff, commands::ruff(rules, &rules.limit_codes), &own_files, root.clone(), PathBuf::new()));
    runs.extend(run_in(Linter::Ruff, commands::ruff(rules, &rules.every_code()), &default_files, root.clone(), PathBuf::new()));
    runs.extend(run_in(Linter::PythonScopes, commands::python_scopes(), &files, root.clone(), PathBuf::new()));
    for (folder, group_files) in ruff_groups {
        let prefix = folder.strip_prefix(request.root).unwrap_or(Path::new("")).to_owned();
        runs.extend(run_in(Linter::RepositoryRuff, commands::repository_ruff(request.config_folder), &group_files, folder, prefix));
    }
    runs.extend(run_in(Linter::Ty, commands::ty(request.config_folder, has_ty_config(request.root), fallback_python.as_deref()), &ty_files, root, PathBuf::new()));
    runs
}
