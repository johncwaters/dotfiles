use crate::generated::{has_generated_header, is_generated_path, path_in_repository};
use crate::language::{Language, extension_of, file_name_of, is_test_file};
use crate::running_program::is_driven_by;
use std::path::Path;

const SETTINGS_FOLDERS: [&str; 3] = ["settings", "config", "conf"];
const MIGRATIONS_FOLDER: &str = "migrations";
const SETTINGS_WORDS: [&str; 3] = ["conf", "gunicorn", "hypercorn"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Generated,
    Test,
    ToolSettings,
    Migration,
    Svelte,
    DrivesTheProgram,
}

pub struct FileKinds {
    path: String,
    kinds: Vec<FileKind>,
}

fn is_read_by_a_tool(file_path: &str) -> bool {
    let lowered = file_name_of(file_path).to_ascii_lowercase();
    let Some(module) = lowered.strip_suffix(".py") else {
        return false;
    };
    let is_in_a_settings_folder = Path::new(file_path).iter().any(|part| SETTINGS_FOLDERS.iter().any(|folder| part == *folder));
    let names_settings = |word: &str| SETTINGS_WORDS.contains(&word) || word.starts_with("settings") || word.ends_with("settings") || word.ends_with("config");
    is_in_a_settings_folder || module.split(['.', '_', '-']).any(names_settings)
}

fn is_a_migration(file_path: &str) -> bool {
    file_path.split('/').rev().skip(1).any(|folder| folder == MIGRATIONS_FOLDER)
}

impl FileKinds {
    pub fn unnamed() -> Self {
        Self { path: String::new(), kinds: Vec::new() }
    }

    pub fn of_path(file_path: &str) -> Self {
        let in_repository = path_in_repository(file_path).unwrap_or(file_path);
        let kinds = [
            (is_generated_path(file_path), FileKind::Generated),
            (is_test_file(in_repository), FileKind::Test),
            (is_read_by_a_tool(in_repository), FileKind::ToolSettings),
            (is_a_migration(in_repository), FileKind::Migration),
            (extension_of(file_path).as_deref() == Some("svelte"), FileKind::Svelte),
        ];
        Self { path: file_path.to_owned(), kinds: kinds.into_iter().filter(|(is_known_so, _)| *is_known_so).map(|(_, kind)| kind).collect() }
    }

    pub fn with_header_of(&self, text: &str) -> Self {
        let from_header = has_generated_header(text).then_some(FileKind::Generated);
        Self { path: self.path.clone(), kinds: self.kinds.iter().copied().chain(from_header).collect() }
    }

    pub fn judged_by_its_code(self, language: Language, text: &str) -> Self {
        let from_code = is_driven_by(&self, language, text).then_some(FileKind::DrivesTheProgram);
        Self { kinds: self.kinds.into_iter().chain(from_code).collect(), path: self.path }
    }

    pub fn include(&self, kind: FileKind) -> bool {
        self.kinds.contains(&kind)
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn include_any_of(&self, kinds: &[FileKind]) -> bool {
        kinds.iter().any(|kind| self.include(*kind))
    }
}
