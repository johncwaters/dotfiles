use super::extended_configs::configs_and_what_they_extend;
use crate::git::{git_answer, git_answer_with_index, listed_paths};
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::{extension_of, file_name_of};
use crate::linters::owners::is_a_linter_config;
use crate::text::{plain_text, read_regular_file};
use nix::errno::Errno;
use nix::sys::signal::kill;
use nix::unistd::{Pid, mkdtemp};
use std::ffi::OsStr;
use std::fs::{DirBuilder, File, copy, create_dir, create_dir_all, read_link, remove_dir_all, remove_file};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, symlink};
use std::path::{Component, Path, PathBuf};

const FOLDER_OPENING: &str = "agent-lint-commit-";
const INSTALLED_PACKAGES: &str = "node_modules";
const CARGO_LOCK: &str = "Cargo.lock";
const CARGO_MANIFEST: &str = "Cargo.toml";
const LINTER_IGNORE_FILE: &str = ".eslintignore";
const BARRIER_TSCONFIG: &str = "{}\n";
const OWNER_ONLY: u32 = 0o700;

pub struct WorkFolder {
    pub path: PathBuf,
    lock: File,
}

pub struct Checkouts {
    work: WorkFolder,
    pub before: PathBuf,
    pub after: PathBuf,
    added_type_configs: Vec<String>,
}

fn on(path: &Path) -> impl Fn(std::io::Error) -> String {
    move |failure| format!("{}: {failure}", path.display())
}

fn is_running(process_id: i32) -> bool {
    kill(Pid::from_raw(process_id), None) != Err(Errno::ESRCH)
}

fn process_named_in(folder_name: &OsStr) -> Option<i32> {
    folder_name.to_str()?.strip_prefix(FOLDER_OPENING)?.split('-').next()?.parse().ok()
}

fn is_locked(folder: &Path) -> bool {
    File::open(folder).is_ok_and(|opened| opened.try_lock().is_err())
}

fn remove_leftovers(parent: &Path, own_folder: &Path) {
    let owner_id = own_folder.metadata().map(|found| found.uid()).ok();
    for entry in parent.read_dir().into_iter().flatten().flatten() {
        let is_left_over = process_named_in(&entry.file_name()).is_some_and(|process_id| !is_running(process_id));
        let is_ours = entry.metadata().is_ok_and(|found| found.is_dir() && Some(found.uid()) == owner_id);
        if is_left_over && is_ours && !is_locked(&entry.path()) {
            remove_dir_all(entry.path()).unwrap_or_default();
        }
    }
}

fn cache_folder() -> PathBuf {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|folder| folder.is_absolute()).map(|folder| folder.join(".cache"));
    xdg.or(home).map_or_else(std::env::temp_dir, |folder| folder.join("agent-lint/commit"))
}

impl WorkFolder {
    pub fn create() -> Result<Self, String> {
        let parent = cache_folder();
        DirBuilder::new().recursive(true).mode(OWNER_ONLY).create(&parent).map_err(on(&parent))?;
        let made = mkdtemp(&parent.join(format!("{FOLDER_OPENING}{}-XXXXXX", std::process::id()))).map_err(|failure| format!("{}: {failure}", parent.display()))?;
        let lock = File::open(&made).map_err(on(&made))?;
        lock.lock().map_err(on(&made))?;
        remove_leftovers(&parent, &made);
        Ok(Self { path: made.canonicalize().map_err(on(&made))?, lock })
    }

    pub fn isolated_slot(&self, name: &str) -> Result<PathBuf, String> {
        let slot = self.path.join(name);
        create_dir_all(&slot).map_err(on(&slot))?;
        let tsconfig = slot.join("tsconfig.json");
        std::fs::write(&tsconfig, BARRIER_TSCONFIG).map_err(on(&tsconfig))?;
        let ty_config = slot.join("ty.toml");
        std::fs::write(&ty_config, "").map_err(on(&ty_config))?;
        Ok(slot.join("tree"))
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        if let Err(failure) = remove_dir_all(&self.path) {
            eprintln!("agent-lint left {} behind: {failure}", self.path.display());
        }
        self.lock.unlock().unwrap_or_default();
    }
}

fn checked_out(repository: &Path, tree: &str, folder: PathBuf) -> Result<PathBuf, String> {
    create_dir(&folder).map_err(on(&folder))?;
    let index_file = folder.with_extension("index");
    git_answer_with_index(repository, &index_file, &["read-tree", tree])?;
    git_answer_with_index(repository, &index_file, &["checkout-index", "--all", &format!("--prefix={}/", folder.display())])?;
    remove_if_present(&folder.join(LINTER_IGNORE_FILE))?;
    Ok(folder)
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    let Ok(found) = path.symlink_metadata() else {
        return Ok(());
    };
    if found.is_dir() {
        return Ok(());
    }
    remove_file(path).map_err(on(path))
}

fn has_only_real_folders(checkout: &Path, file_path: &str) -> bool {
    let folders = Path::new(file_path).ancestors().skip(1).filter(|folder| *folder != Path::new(""));
    folders.map(|folder| checkout.join(folder)).all(|folder| folder.symlink_metadata().map_or(true, |found| found.is_dir()))
}

fn copy_files(source: &Path, destination: &Path, file_paths: &[String]) -> Result<(), String> {
    for file_path in file_paths.iter().filter(|file_path| [source, destination].iter().all(|checkout| has_only_real_folders(checkout, file_path))) {
        let (from, to) = (source.join(file_path), destination.join(file_path));
        if !from.is_file() {
            remove_if_present(&to)?;
            continue;
        }
        if to.symlink_metadata().is_ok_and(|found| found.is_dir()) {
            continue;
        }
        remove_if_present(&to)?;
        create_dir_all(to.parent().unwrap_or(destination)).map_err(on(&to))?;
        copy(&from, &to).map_err(on(&to))?;
    }
    Ok(())
}

pub fn is_a_type_config(file_path: &str) -> bool {
    let name = file_name_of(file_path).to_ascii_lowercase();
    ["tsconfig", "jsconfig"].iter().any(|opening| name.starts_with(opening)) && name.ends_with(".json")
}

pub fn without_dots(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut plain, component| {
        match component {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            _ => plain.push(component),
        }
        plain
    })
}

fn workspace_package(repository: &Path, folder: &Path, package_link: &Path) -> Option<PathBuf> {
    let linked = without_dots(&folder.join(read_link(package_link).ok()?));
    let in_repository = linked.strip_prefix(repository).ok()?;
    let is_installed = in_repository.iter().any(|part| part == INSTALLED_PACKAGES);
    (!is_installed && in_repository != Path::new("")).then(|| in_repository.to_owned())
}

pub(super) fn link_packages(repository: &Path, checkout: &Path, live_folder: PathBuf, linked_folder: PathBuf) -> Result<(), String> {
    let mut folders = vec![(live_folder, linked_folder)];
    while let Some((live, linked)) = folders.pop() {
        create_dir(&linked).map_err(on(&linked))?;
        for entry in live.read_dir().map_err(on(&live))?.flatten() {
            let (package, link) = (entry.path(), linked.join(entry.file_name()));
            let is_scope = entry.file_name().to_string_lossy().starts_with('@') && entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_scope {
                folders.push((package, link));
                continue;
            }
            let target = workspace_package(repository, &live, &package).map_or(package, |in_repository| checkout.join(in_repository));
            symlink(target, &link).map_err(on(&link))?;
        }
    }
    Ok(())
}

pub fn is_stale_venv(folder: &Path) -> bool {
    let config = folder.join("pyvenv.cfg");
    let Some(text) = read_regular_file(&config, MAX_JUDGED_BYTES) else {
        return false;
    };
    let home_line = plain_text(&text).lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("home")).then(|| value.trim().to_owned())
    });
    home_line.is_none_or(|home_path| !Path::new(&home_path).is_dir())
}

fn link_ignored(repository: &Path, checkout: &Path, ignored: &str) -> Result<(), String> {
    let (live, linked) = (repository.join(ignored), checkout.join(ignored));
    if linked.symlink_metadata().is_ok() || !has_only_real_folders(checkout, ignored) || !linked.parent().is_some_and(Path::exists) {
        return Ok(());
    }
    if live.is_dir() && is_stale_venv(&live) {
        return Ok(());
    }
    match file_name_of(ignored) {
        INSTALLED_PACKAGES if live.is_dir() => link_packages(repository, checkout, live, linked),
        CARGO_LOCK => copy(&live, &linked).map(|_| ()).map_err(on(&linked)),
        _ => symlink(&live, &linked).map_err(on(&linked)),
    }
}

fn is_safe_beside_build_scripts(ignored: &str) -> bool {
    [INSTALLED_PACKAGES, CARGO_LOCK].contains(&file_name_of(ignored))
}

fn touches_rust(file_path: &str) -> bool {
    extension_of(file_path).as_deref() == Some("rs") || file_name_of(file_path) == CARGO_MANIFEST
}

impl Checkouts {
    pub fn of(repository: &Path, trees: [&str; 2], changed_paths: &[String]) -> Result<Self, String> {
        let has_rust = changed_paths.iter().any(|file_path| touches_rust(file_path));
        let work = WorkFolder::create()?;
        let ignored = git_answer(repository, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"])?;
        let before = checked_out(repository, trees[0], work.isolated_slot("before")?)?;
        let after = checked_out(repository, trees[1], work.isolated_slot("after")?)?;
        let earlier_paths = listed_paths(&git_answer(repository, &["ls-tree", "-r", "-z", "--name-only", trees[0]])?);
        let earlier_configs = configs_and_what_they_extend(&before, earlier_paths);
        let is_linter_config = |file_path: &String| is_a_linter_config(file_name_of(file_path)) || earlier_configs.contains(file_path);
        let (linter_configs, others): (Vec<String>, Vec<String>) = changed_paths.iter().cloned().partition(is_linter_config);
        copy_files(&before, &after, &linter_configs)?;
        let added_type_configs = others.into_iter().filter(|file_path| is_a_type_config(file_path) && !before.join(file_path).exists()).collect();
        for checkout in [&before, &after] {
            let ignored_paths = listed_paths(&ignored);
            let entries = ignored_paths.iter().map(|entry| entry.trim_end_matches('/'));
            entries.filter(|entry| !has_rust || is_safe_beside_build_scripts(entry)).try_for_each(|entry| link_ignored(repository, checkout, entry))?;
        }
        Ok(Self { work, before, after, added_type_configs })
    }

    pub fn folder(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self.work.path.join(name);
        create_dir_all(&folder).map_err(on(&folder))?;
        Ok(folder)
    }

    pub fn with_the_later_type_configs<Judged>(&self, judge: impl FnOnce() -> Judged) -> Result<Judged, String> {
        if self.added_type_configs.is_empty() {
            return Ok(judge());
        }
        let kept = self.folder("committed-configs")?;
        copy_files(&self.before, &kept, &self.added_type_configs)?;
        copy_files(&self.after, &self.before, &self.added_type_configs)?;
        let judged = judge();
        copy_files(&kept, &self.before, &self.added_type_configs)?;
        Ok(judged)
    }
}
