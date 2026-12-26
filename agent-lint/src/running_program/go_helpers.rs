use super::blocks::{Block, is_one_running, words_of};
use super::evidence::drives_from_go;
use super::helpers::text_of;
use super::imports::{folders_up_to_the_top, is_named_as_a_helper};
use super::source::Source;
use crate::language::Language::Go;
use crate::pattern::Pattern;
use std::path::{Path, PathBuf};

const MAX_FILES_READ: usize = 128;
const SETUP_OF_EVERY_TEST: &str = "TestMain";

static FUNCTION: Pattern = Pattern::new(r"(?m)^(func)[ \t]+(?:\([^)\n]*\)[ \t]*)?(\w+)([^\n]*(?:\n(?!func\b|type\b|var\b|const\b|\})[^\n]*)*)");
static ASSIGNED: Pattern = Pattern::new(r"(?m)^[ \t]+(\w+)(?:[ \t]*,[ \t]*\w+)*[ \t]*=[^=]");
static IMPORTED_PACKAGE: Pattern = Pattern::new(r#"(?m)^[ \t]*(?:import[ \t]+)?(?:[\w.]+[ \t]+)?"([\w.\-/]+/[\w.\-]+)"[ \t]*\r?$"#);

fn files_in(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok).map(|entry| entry.path());
    entries.filter(|file| file.to_string_lossy().ends_with(ending)).take(MAX_FILES_READ).collect()
}

fn package_folder(importer: &Path, package: &str) -> Option<PathBuf> {
    let folders = folders_up_to_the_top(importer);
    let endings = package.match_indices('/').map(|(slash, _)| &package[slash + 1..]);
    endings.flat_map(|ending| folders.iter().map(move |folder| folder.join(ending))).find(|folder| folder.is_dir())
}

fn functions_in(file: &Path) -> Vec<Block> {
    let text = text_of(file).unwrap_or_default();
    let code = Source::read(&text, Go).code;
    let mut functions = Vec::new();
    for found in FUNCTION.captures_in(&code) {
        let (name, body) = (found.group(2), found.group(3));
        let is_running = drives_from_go(body);
        functions.push(Block::of(name, body, is_running));
        if name == SETUP_OF_EVERY_TEST {
            functions.extend(ASSIGNED.captures_in(body).iter().map(|assigned| Block::of(assigned.group(1), body, is_running)));
        }
    }
    functions
}

pub fn uses_a_running_function(importer: &Path, source: &Source) -> bool {
    let beside = importer.parent().map(|folder| files_in(folder, "_test.go")).unwrap_or_default();
    let packages = IMPORTED_PACKAGE.captures_in(source.text).into_iter().map(|found| found.group(1)).filter(|package| is_named_as_a_helper(package));
    let from_helpers = packages.filter_map(|package| package_folder(importer, package)).flat_map(|folder| files_in(&folder, ".go"));
    let files = beside.into_iter().chain(from_helpers).filter(|file| file != importer).take(MAX_FILES_READ);
    let functions: Vec<Block> = files.flat_map(|file| functions_in(&file)).collect();
    is_one_running(&functions, &words_of(&source.code).collect())
}
