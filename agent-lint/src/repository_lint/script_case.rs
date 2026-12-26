use std::collections::{BTreeSet, HashMap};
use std::fs::{create_dir_all, remove_dir_all};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

const BARRIER_TSCONFIG: &str = "{}\n";

pub struct LowercaseView {
    slot: PathBuf,
    pub root: PathBuf,
    aliases: HashMap<String, String>,
    targets_by_original: HashMap<String, String>,
}

fn has_uppercase_extension(file_path: &str) -> bool {
    Path::new(file_path).extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.bytes().any(|byte| byte.is_ascii_uppercase()))
}

fn expanded_folders(files: &[&String]) -> BTreeSet<PathBuf> {
    let mut expanded = BTreeSet::new();
    expanded.insert(PathBuf::new());
    for file_path in files {
        let mut parent = Path::new(file_path).parent();
        while let Some(folder) = parent {
            expanded.insert(folder.to_owned());
            parent = folder.parent();
        }
    }
    expanded
}

fn mirror_folder(root: &Path, view_root: &Path, folder: &Path, expanded: &BTreeSet<PathBuf>) -> Option<()> {
    create_dir_all(view_root.join(folder)).ok()?;
    for entry in root.join(folder).read_dir().ok()?.flatten() {
        let relative = if folder.as_os_str().is_empty() { PathBuf::from(entry.file_name()) } else { folder.join(entry.file_name()) };
        if !expanded.contains(&relative) {
            symlink(root.join(&relative), view_root.join(&relative)).ok()?;
        }
    }
    Some(())
}

fn unique_alias(view_root: &Path, file_path: &str, index: usize) -> Option<String> {
    let path = Path::new(file_path);
    let parent = path.parent().unwrap_or(Path::new(""));
    let stem = path.file_stem()?.to_str()?;
    let lower_extension = path.extension()?.to_str()?.to_ascii_lowercase();
    for attempt in 0..1024usize {
        let name = if attempt == 0 { format!("agent_lint_case_{index}_{stem}.{lower_extension}") } else { format!("agent_lint_case_{index}_{attempt}_{stem}.{lower_extension}") };
        let relative = if parent.as_os_str().is_empty() { name } else { format!("{}/{name}", parent.to_string_lossy()) };
        if view_root.join(&relative).symlink_metadata().is_err() {
            return Some(relative);
        }
    }
    None
}

impl LowercaseView {
    pub fn for_scripts(root: &Path, build_folder: &Path, scripts: &[String]) -> Option<Self> {
        let uppercase: Vec<&String> = scripts.iter().filter(|file_path| has_uppercase_extension(file_path) && root.join(file_path).is_file()).collect();
        if uppercase.is_empty() {
            return None;
        }
        let slot = build_folder.join("uppercase-scripts");
        if slot.exists() {
            remove_dir_all(&slot).ok()?;
        }
        let view_root = slot.join("tree");
        create_dir_all(&view_root).ok()?;
        std::fs::write(slot.join("tsconfig.json"), BARRIER_TSCONFIG).ok()?;
        let expanded = expanded_folders(&uppercase);
        for folder in &expanded {
            mirror_folder(root, &view_root, folder, &expanded)?;
        }
        let mut aliases = HashMap::new();
        let mut targets_by_original = HashMap::new();
        for (index, original) in uppercase.into_iter().enumerate() {
            let alias = unique_alias(&view_root, original, index)?;
            symlink(root.join(original), view_root.join(&alias)).ok()?;
            aliases.insert(alias.clone(), original.clone());
            targets_by_original.insert(original.clone(), alias);
        }
        Some(Self { slot, root: view_root, aliases, targets_by_original })
    }

    pub fn mapped_targets(&self, targets: Vec<String>) -> Vec<String> {
        targets.into_iter().map(|target| self.targets_by_original.get(&target).cloned().unwrap_or(target)).collect()
    }

    pub fn original_path(&self, reported: &str) -> String {
        self.aliases.get(reported).cloned().unwrap_or_else(|| reported.to_owned())
    }
}

impl Drop for LowercaseView {
    fn drop(&mut self) {
        remove_dir_all(&self.slot).unwrap_or_default();
    }
}
