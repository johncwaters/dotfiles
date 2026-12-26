use super::helpers::text_of;
use super::script_modules::modules_giving_names;
use super::source::Source;
use crate::language::Language::{self, Dart, Ruby, Tsx, TypeScript};
use crate::module_paths::script_resolver;
use crate::pattern::Pattern;
use oxc_resolver::Resolver;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};

const MAX_IMPORTS_RESOLVED: usize = 32;
const MAX_FOLDERS_CLIMBED: usize = 8;
const VERSIONS_OF_OUR_OWN: [&str; 5] = ["\"workspace:", "\"file:", "\"link:", "\"portal:", "\"*"];
const SCRIPT_ENDINGS: [&str; 9] = ["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"];

static NAMED_AS_A_HELPER: Pattern = Pattern::new(concat!(
    r"(?i)(?:fixtures?|helpers?|harness)(?:[/._-]|$)|(?:^|[/._-])(?:support|testing)(?:[/._-]|$)",
    r"|(?:^|[/._-])tests?[_-]?(?:utils?|setup|env|servers?|apps?|clients?|bed|kit|data|lib|context|runner|cli|process)?(?:[/.]|$)",
));
static OF_A_LIBRARY: Pattern =
    Pattern::new(r"^(?:@testing-library|@vue/test-utils|@angular|@nestjs/testing|@apollo/client|react-dom|@storybook|testfixtures|(?:numpy|pandas|django|sqlalchemy|torch)\.)");
static ALIASED_FOLDER: Pattern = Pattern::new(r"^[~@#]\w*/");
static DART_IMPORT: Pattern = Pattern::new(r#"(?m)^import\s+['"]([^:'"\n]+\.dart)['"]"#);
static RUBY_IMPORT: Pattern = Pattern::new(r#"(?m)^[ \t]*require_relative[ (]+['"]([^'"\n]+)['"]"#);

pub enum Imported {
    File(PathBuf),
    UnknownHelper,
}

pub fn is_named_as_a_helper(path: &str) -> bool {
    NAMED_AS_A_HELPER.matches(path)
}

pub fn folders_up_to_the_top(file: &Path) -> Vec<&Path> {
    let mut is_below_the_top = true;
    let folders = file.ancestors().skip(1).take(MAX_FOLDERS_CLIMBED);
    folders.take_while(|folder| std::mem::replace(&mut is_below_the_top, !folder.join(".git").exists())).collect()
}

pub fn names_a_library(module: &str) -> bool {
    OF_A_LIBRARY.matches(module)
}

fn is_installed_from_a_registry(importer: &Path, module: &str) -> bool {
    let names_a_scope = module.starts_with('@');
    let package_end = module.match_indices('/').nth(usize::from(names_a_scope)).map_or(module.len(), |(slash, _)| slash);
    let listing = format!("\"{}\"", &module[..package_end]);
    folders_up_to_the_top(importer).into_iter().filter_map(|folder| text_of(&folder.join("package.json"))).any(|manifest| {
        let listed = manifest.find(&listing).map(|start| manifest[start + listing.len()..].trim_start_matches([' ', ':']));
        listed.is_some_and(|version| version.starts_with('"') && !VERSIONS_OF_OUR_OWN.iter().any(|own| version.starts_with(own)))
    })
}

fn script_file_on_disk(importer: &Path, module: &str) -> Option<PathBuf> {
    let without_ending = module.strip_suffix(".js").unwrap_or(module);
    let find = |folder: PathBuf, path: &str| SCRIPT_ENDINGS.iter().map(|ending| folder.join(format!("{path}{ending}"))).find(|file| file.is_file());
    if module.starts_with('.') {
        return find(importer.parent()?.to_owned(), module).or_else(|| find(importer.parent()?.to_owned(), without_ending));
    }
    let path = &module[ALIASED_FOLDER.first_in(module)?.end..];
    folders_up_to_the_top(importer).into_iter().flat_map(|folder| [folder.to_owned(), folder.join("src")]).find_map(|folder| find(folder, path))
}

fn beside(importer: &Path, relative: &str) -> Option<Imported> {
    let file = importer.parent()?.join(relative);
    let is_known = file.exists();
    (is_known || is_named_as_a_helper(relative)).then_some(if is_known { Imported::File(file) } else { Imported::UnknownHelper })
}

pub struct Imports {
    language: Language,
    resolver: OnceCell<Resolver>,
}

impl Imports {
    pub fn of_language(language: Language) -> Self {
        Self { language, resolver: OnceCell::new() }
    }

    fn script_file(&self, importer: &Path, module: &str) -> Option<Imported> {
        let resolved = self.resolver.get_or_init(script_resolver).resolve_file(importer, module).ok().map(|found| found.path().to_owned());
        let is_an_unknown_helper = || is_named_as_a_helper(module) && !names_a_library(module) && !is_installed_from_a_registry(importer, module);
        let unknown = || is_an_unknown_helper().then_some(Imported::UnknownHelper);
        resolved.or_else(|| script_file_on_disk(importer, module)).map(Imported::File).or_else(unknown)
    }

    pub fn read_in(&self, importer: &Path, source: &Source) -> Vec<Imported> {
        let of_scripts = || modules_giving_names(source).into_iter().filter(|module| !module.starts_with("node:")).filter_map(|module| self.script_file(importer, module));
        match self.language {
            TypeScript | Tsx => of_scripts().take(MAX_IMPORTS_RESOLVED).collect(),
            Dart => DART_IMPORT.captures_in(source.text).iter().filter_map(|found| beside(importer, found.group(1))).collect(),
            Ruby => RUBY_IMPORT.captures_in(source.text).iter().filter_map(|found| beside(importer, &format!("{}.rb", found.group(1).trim_end_matches(".rb")))).collect(),
            _ => Vec::new(),
        }
    }
}
