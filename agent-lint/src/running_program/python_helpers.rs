use super::blocks::{Block, is_one_running, words_of};
use super::evidence::{drives_from_python, shows_a_running_program};
use super::helpers::{is_a_helper_of, text_of};
use super::imports::{Imported, folders_up_to_the_top, is_named_as_a_helper, names_a_library};
use super::python_names::{FullNames, PythonImport, python_imports};
use super::source::Source;
use crate::language::Language::Python;
use crate::pattern::Pattern;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const FIXTURE_FILE: &str = "conftest.py";
const PACKAGE_FILE: &str = "__init__.py";
const MAX_IMPORTS_READ: usize = 32;

static BLOCK: Pattern =
    Pattern::new(concat!(r"(?m)^((?:@[^\n]*\n(?:(?![@A-Za-z])[^\n]*\n)*)*)(?:(?:(?:async[ \t]+)?def|class)[ \t]+(?=\w)|(?=\w+[ \t]*(?::[^=\n]+)?=[^=]))(\w+)", r"([^\n]*(?:\n(?![@A-Za-z])[^\n]*)*)",));
static PARAMETERS: Pattern = Pattern::new(r"\bdef\s+\w+\s*\(([^)]*)\)");
static NAMED_FIXTURES: Pattern = Pattern::new(r"\b(?:usefixtures|getfixturevalue)\(([^)]*)\)");
static FIXTURE_NAME: Pattern = Pattern::new(r#"\bname\s*=\s*["'](\w+)"#);
static PLUGINS: Pattern = Pattern::new(r#"\bpytest_plugins\s*=\s*([\[(][^\])]*|["'][\w.]+)"#);

fn file_of(folder: &Path, module: &str) -> Option<PathBuf> {
    let relative: PathBuf = module.split('.').collect();
    [folder.join(&relative).with_extension("py"), folder.join(&relative).join(PACKAGE_FILE)].into_iter().find(|file| file.is_file())
}

fn files_of(importer: &Path, imported: &PythonImport) -> Vec<Imported> {
    let is_relative = imported.dot_count > 0;
    let folders: Vec<&Path> = if is_relative { importer.ancestors().nth(imported.dot_count).into_iter().collect() } else { folders_up_to_the_top(importer) };
    let find = |module: &str| folders.iter().find_map(|folder| file_of(folder, module));
    let module_file = find(imported.module).filter(|_| !imported.module.is_empty());
    let is_one_module = module_file.as_ref().is_some_and(|file| !file.ends_with(PACKAGE_FILE));
    let (first_folder, is_nested) = imported.module.split_once('.').map_or((imported.module, false), |(first, _)| (first, true));
    let is_ours = is_relative || folders.iter().any(|folder| folder.join(first_folder).is_dir());
    let is_unknown = |name: &str, can_be_ours: bool| can_be_ours && is_named_as_a_helper(name) && !names_a_library(name);
    let submodules = imported.names.iter().filter(|_| !is_one_module).filter_map(|bound| {
        let path = if imported.module.is_empty() { bound.name.to_owned() } else { format!("{}.{}", imported.module, bound.name) };
        let unknown = || is_unknown(bound.name, is_ours).then_some(Imported::UnknownHelper);
        find(&path).map(Imported::File).or_else(unknown)
    });
    let mut files: Vec<Imported> = submodules.collect();
    if module_file.is_none() && files.is_empty() && is_unknown(&imported.module.replace('.', "/"), is_ours || !is_nested) {
        files.push(Imported::UnknownHelper);
    }
    files.extend(module_file.map(Imported::File));
    files
}

fn is_running_somewhere(importer: &Path, imported: &Imported) -> bool {
    let Imported::File(file) = imported else {
        return true;
    };
    is_a_helper_of(importer, file) && text_of(file).is_none_or(|text| shows_a_running_program(Python, &Source::read(&text, Python)))
}

fn names_from_running_helpers(file: &Path, code: &str) -> HashSet<String> {
    let imports = python_imports(code);
    let running = imports.iter().take(MAX_IMPORTS_READ).filter(|imported| files_of(file, imported).iter().any(|found| is_running_somewhere(file, found)));
    running.flat_map(|imported| imported.names.iter().map(|bound| bound.local_name.to_owned()).chain([imported.module.to_owned()])).collect()
}

fn blocks_of(file: &Path, source: &Source) -> Vec<Block> {
    let (full_names, given_on) = (FullNames::read(&source.code), names_from_running_helpers(file, &source.code));
    let found = BLOCK.captures_in(&source.code).into_iter();
    let own = found.map(|found| {
        let decorators = &source.text[found.range.start..found.range.start + found.group(1).len()];
        let given_name = FIXTURE_NAME.captures_in(decorators).first().map(|named| named.group(1));
        Block::of(given_name.unwrap_or_else(|| found.group(2)), found.group(3), drives_from_python(found.group(3), &full_names))
    });
    own.chain(given_on.iter().map(|name| Block::of(name, "", true))).collect()
}

fn blocks_in(file: &Path) -> Vec<Block> {
    text_of(file).map(|text| blocks_of(file, &Source::read(&text, Python))).unwrap_or_default()
}

fn plugin_files(file: &Path, source: &Source) -> Vec<PathBuf> {
    let plugins = PLUGINS.captures_in(source.text);
    let modules = plugins.iter().flat_map(|found| found.group(1).split(|letter: char| !letter.is_alphanumeric() && !"_.".contains(letter))).filter(|module| !module.is_empty());
    let named = modules.map(|module| PythonImport { dot_count: 0, module, names: Vec::new() });
    let starred = python_imports(&source.code).into_iter().filter(|imported| imported.names.iter().any(|bound| bound.name == "*"));
    let files = named.chain(starred).take(MAX_IMPORTS_READ).flat_map(|imported| files_of(file, &imported));
    files.filter_map(|imported| if let Imported::File(found) = imported { Some(found) } else { None }).collect()
}

fn fixtures_around(importer: &Path) -> Vec<Block> {
    let mut fixtures = Vec::new();
    for fixture_file in folders_up_to_the_top(importer).into_iter().map(|folder| folder.join(FIXTURE_FILE)).filter(|file| file != importer) {
        let text = text_of(&fixture_file).unwrap_or_default();
        let source = Source::read(&text, Python);
        fixtures.extend(blocks_of(&fixture_file, &source));
        fixtures.extend(plugin_files(&fixture_file, &source).iter().flat_map(|file| blocks_in(file)));
    }
    fixtures
}

fn imports_a_running_name(importer: &Path, source: &Source) -> bool {
    let used_names: HashSet<&str> = words_of(&source.code).collect();
    let files = python_imports(&source.code).into_iter().take(MAX_IMPORTS_READ).flat_map(|imported| files_of(importer, &imported));
    let gives_a_running_name = |imported: &Imported| match imported {
        Imported::UnknownHelper => true,
        Imported::File(file) => is_a_helper_of(importer, file) && is_one_running(&blocks_in(file), &used_names),
    };
    files.into_iter().any(|imported| is_running_somewhere(importer, &imported) || gives_a_running_name(&imported))
}

pub fn uses_a_running_helper(importer: &Path, source: &Source) -> bool {
    let named = PARAMETERS.captures_in(&source.code).into_iter().chain(NAMED_FIXTURES.captures_in(source.text));
    let fixture_names: HashSet<&str> = named.flat_map(|found| words_of(found.group(1))).collect();
    !fixture_names.is_empty() && is_one_running(&fixtures_around(importer), &fixture_names) || imports_a_running_name(importer, source)
}
