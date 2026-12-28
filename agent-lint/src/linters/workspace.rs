use super::{LintedFile, Linter};
use nix::unistd::mkdtemp;
use std::fs::{DirEntry, create_dir, read_to_string, remove_dir_all, write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
const FOLDER_OPENING: &str = "agent-lint-write-";
const ABANDONED_AFTER: Duration = Duration::from_mins(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Before,
    After,
}

pub struct Workspace {
    folder: PathBuf,
}

impl Side {
    pub const BOTH: [Self; 2] = [Self::Before, Self::After];

    fn folder_name(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
        }
    }

    pub fn of_linted_path(linted_path: &str) -> Option<(Self, usize)> {
        let (folders, file_name) = linted_path.rsplit_once('/')?;
        let side = Self::BOTH.into_iter().find(|side| folders.ends_with(side.folder_name()))?;
        let index = file_name.split('.').next()?.parse().ok()?;
        Some((side, index))
    }
}

pub fn linted_path(side: Side, index: usize, file: &LintedFile) -> String {
    format!("{}/{index}.{}", side.folder_name(), file.extension)
}

fn is_abandoned(entry: &DirEntry, owner_id: u32) -> bool {
    let is_named_so = entry.file_name().to_str().is_some_and(|name| name.starts_with(FOLDER_OPENING));
    let is_old = |modified: std::time::SystemTime| modified.elapsed().is_ok_and(|age| age > ABANDONED_AFTER);
    is_named_so && entry.metadata().is_ok_and(|found| found.is_dir() && found.uid() == owner_id && found.modified().is_ok_and(is_old))
}

fn remove_folder(folder: &Path) {
    if let Err(failure) = remove_dir_all(folder) {
        eprintln!("agent-lint left {} behind: {failure}", folder.display());
    }
}

impl Workspace {
    pub fn create() -> Option<Self> {
        let folder = mkdtemp(&std::env::temp_dir().join(format!("{FOLDER_OPENING}XXXXXX"))).ok()?;
        let workspace = Self { folder };
        Side::BOTH.into_iter().try_for_each(|side| create_dir(workspace.folder.join(side.folder_name()))).ok()?;
        Some(workspace)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn keep(&self, side: Side, index: usize, file: &LintedFile) -> Option<()> {
        let text = match side {
            Side::Before => file.before,
            Side::After => file.after,
        };
        if text.is_empty() {
            return Some(());
        }
        write(self.folder.join(linted_path(side, index, file)), text).ok()
    }

    pub fn output_path(&self, linter: Linter) -> PathBuf {
        self.folder.join(format!("output-{linter:?}.json"))
    }

    pub fn output_of(&self, linter: Linter) -> Option<String> {
        let output_path = self.output_path(linter);
        let size = output_path.metadata().ok()?.len();
        (size <= MAX_OUTPUT_BYTES).then(|| read_to_string(output_path).ok())?
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let own_user = self.folder.metadata().map(|own_folder| own_folder.uid());
        remove_folder(&self.folder);
        let (Ok(owner_id), Ok(entries)) = (own_user, std::env::temp_dir().read_dir()) else {
            return;
        };
        entries.flatten().filter(|entry| is_abandoned(entry, owner_id)).for_each(|entry| remove_folder(&entry.path()));
    }
}
