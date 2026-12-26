use super::evidence::shows_a_running_program;
use super::go_helpers::uses_a_running_function;
use super::imports::{Imported, Imports, is_named_as_a_helper};
use super::python_helpers::uses_a_running_helper;
use super::source::Source;
use crate::generated::path_in_repository;
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::Language::{self, Go, Python};
use crate::language::is_test_file;
use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_HELPERS_READ: usize = 24;

fn path_from_where_they_part<'file>(file: &'file Path, test_file: &Path) -> &'file Path {
    let shared = test_file.ancestors().skip(1).find_map(|folder| file.strip_prefix(folder).ok());
    shared.unwrap_or(file)
}

pub fn is_a_helper_of(test_file: &Path, file: &Path) -> bool {
    let full_path = file.to_string_lossy();
    let path = path_in_repository(&full_path).unwrap_or(&full_path);
    let is_named_so = || is_named_as_a_helper(&path_from_where_they_part(file, test_file).to_string_lossy());
    (is_test_file(path) || is_named_so()) && !file.iter().any(|folder| folder == "node_modules")
}

pub fn text_of(file: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let is_readable_to_its_end = std::fs::metadata(file).ok()?.is_file();
    File::open(file).ok().filter(|_| is_readable_to_its_end)?.take(MAX_JUDGED_BYTES as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn imports_a_running_helper(importer: &Path, language: Language, source: &Source) -> bool {
    let imports = Imports::of_language(language);
    let mut waiting: VecDeque<Imported> = imports.read_in(importer, source).into();
    let mut read: HashSet<PathBuf> = HashSet::new();
    while let Some(imported) = waiting.pop_front() {
        let Imported::File(file) = imported else {
            return true;
        };
        if !is_a_helper_of(importer, &file) || !read.insert(file.clone()) {
            continue;
        }
        let Some(text) = text_of(&file).filter(|_| read.len() <= MAX_HELPERS_READ) else {
            return true;
        };
        let helper = Source::read(&text, language);
        if shows_a_running_program(language, &helper) {
            return true;
        }
        waiting.extend(imports.read_in(&file, &helper));
    }
    false
}

pub fn is_shown_by_a_helper(file_path: &str, language: Language, source: &Source) -> bool {
    let Some(importer) = (!file_path.is_empty()).then(|| std::path::absolute(file_path).ok()).flatten() else {
        return false;
    };
    match language {
        Python => uses_a_running_helper(&importer, source),
        Go => uses_a_running_function(&importer, source),
        _ => imports_a_running_helper(&importer, language, source),
    }
}
