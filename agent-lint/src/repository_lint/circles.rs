use super::{Answer, Finding, Request};
use crate::file_kind::{FileKind, FileKinds};
use crate::language::Language;
use crate::linters::Linter;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::Lines;
use oxc_resolver::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

const EXTENSIONS: [&str; 9] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json"];
const SOURCES_BY_WRITTEN_EXTENSION: [(&str, &[&str]); 4] = [(".js", &[".ts", ".tsx", ".js"]), (".jsx", &[".tsx", ".jsx"]), (".mjs", &[".mts", ".mjs"]), (".cjs", &[".cts", ".cjs"])];
const READ_EXTENSIONS: [&str; 8] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];
const TYPE_POSITIONS: [&str; 3] = ["import_statement", "type_query", "nested_type_identifier"];
const CIRCLE_CODE: &str = "house(no-import-circle)";

#[derive(Clone)]
struct Import {
    file_path: String,
    line: usize,
}

struct ImportReader<'request> {
    root: &'request Path,
    must_end_at: Instant,
    resolver: Resolver,
    imports_by_file: HashMap<String, Rc<Vec<Import>>>,
    complaints: BTreeSet<(Option<String>, String)>,
}

struct Circle {
    file_path: String,
    line: usize,
    members: Vec<String>,
}

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

fn resolver() -> Resolver {
    Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        extensions: owned(&EXTENSIONS),
        extension_alias: SOURCES_BY_WRITTEN_EXTENSION.iter().map(|(written, sources)| ((*written).to_owned(), owned(sources))).collect(),
        condition_names: owned(&["import", "module", "default"]),
        main_fields: owned(&["module", "main"]),
        ..ResolveOptions::default()
    })
}

fn is_type_only(statement_or_name: Place) -> bool {
    let kinds: Vec<&str> = statement_or_name.children().take(2).map(Place::kind).collect();
    match statement_or_name.kind() {
        "import_statement" | "export_statement" => kinds.get(1) == Some(&"type"),
        _ => kinds.len() > 1 && kinds[0] == "type",
    }
}

fn names_used_as_values<'tree>(tree: &'tree SyntaxTree<'tree>) -> HashSet<&'tree str> {
    let mut names = HashSet::new();
    let mut erased_until = 0;
    for place in tree.places().filter(|place| place.kind() != "program") {
        let is_erased = TYPE_POSITIONS.contains(&place.kind()) || (place.kind() == "export_statement" && is_type_only(place));
        if place.start() < erased_until {
            continue;
        }
        if is_erased {
            erased_until = place.range().end;
            continue;
        }
        if ["identifier", "shorthand_property_identifier"].contains(&place.kind()) {
            names.insert(place.text());
        }
    }
    names
}

fn is_erased_import(statement: Place, values: &HashSet<&str>) -> bool {
    let Some(clause) = statement.children().find(|child| child.kind() == "import_clause") else {
        return false;
    };
    let default_names = clause.children().filter(|child| child.kind() == "identifier");
    let bindings = clause.within().filter(|place| ["import_specifier", "namespace_import"].contains(&place.kind()) && !is_type_only(*place));
    let listed_names = bindings.filter_map(|binding| binding.children().filter(|child| child.kind() == "identifier").last());
    !default_names.chain(listed_names).any(|name| values.contains(name.text()))
}

fn exports_types_alone(statement: Place) -> bool {
    let mut specifiers = statement.within().filter(|place| place.kind() == "export_specifier").peekable();
    specifiers.peek().is_some() && specifiers.all(is_type_only)
}

fn runtime_imports(tree: &SyntaxTree) -> Vec<(String, usize)> {
    let lines = Lines::of(tree.text);
    let is_top_level = |place: &Place| place.parent().is_some_and(|parent| parent.kind() == "program");
    let statements: Vec<Place> = tree.places().filter(|place| is_top_level(place) && place.field("source").is_some() && !is_type_only(*place)).collect();
    if statements.is_empty() {
        return Vec::new();
    }
    let values = names_used_as_values(tree);
    let is_erased = |statement: Place| if statement.kind() == "import_statement" { is_erased_import(statement, &values) } else { exports_types_alone(statement) };
    let specifier_of = |statement: Place| Some((statement.field("source")?.text().trim_matches(['"', '\'']).to_owned(), lines.number_of(statement.start()) + 1));
    statements.into_iter().filter(|statement| !is_erased(*statement)).filter_map(specifier_of).collect()
}

impl ImportReader<'_> {
    fn resolved(&mut self, importer: &Path, specifier: &str) -> Option<String> {
        match self.resolver.resolve_file(importer, specifier) {
            Ok(resolution) => {
                let file_path = resolution.path().strip_prefix(self.root).ok()?.to_str()?.to_owned();
                (!file_path.contains("node_modules")).then_some(file_path)
            }
            Err(failure @ (ResolveError::TsconfigLoadFailed { .. } | ResolveError::TsconfigCircularExtend(_))) => {
                self.complaints.insert((None, failure.to_string()));
                None
            }
            Err(_) => None,
        }
    }

    fn read_imports(&mut self, file_path: &str) -> Vec<Import> {
        let importer = self.root.join(file_path);
        let is_read = READ_EXTENSIONS.iter().any(|extension| importer.extension().is_some_and(|written| written.eq_ignore_ascii_case(extension)));
        let Some(text) = is_read.then(|| std::fs::read_to_string(&importer).ok()).flatten() else {
            return Vec::new();
        };
        let kinds = FileKinds::of_path(file_path).with_header_of(&text);
        let Some(grammar) = Language::of_file(file_path, &text).and_then(Language::grammar).filter(|_| !kinds.include(FileKind::Generated)) else {
            return Vec::new();
        };
        let Some(written) = SyntaxTree::read(&text, &grammar, &kinds, runtime_imports) else {
            self.complaints.insert((Some(file_path.to_owned()), format!("{file_path} cannot be parsed")));
            return Vec::new();
        };
        let mut imports: Vec<Import> = Vec::new();
        for (specifier, line) in written {
            let imported = self.resolved(&importer, &specifier).filter(|imported| imported != file_path && !imports.iter().any(|known| known.file_path == *imported));
            imports.extend(imported.map(|imported_path| Import { file_path: imported_path, line }));
        }
        imports
    }

    fn imports_of(&mut self, file_path: &str) -> Rc<Vec<Import>> {
        if let Some(known) = self.imports_by_file.get(file_path) {
            return Rc::clone(known);
        }
        if Instant::now() > self.must_end_at {
            self.complaints.insert((None, "it took too long".to_owned()));
            return Rc::default();
        }
        let imports = Rc::new(self.read_imports(file_path));
        self.imports_by_file.insert(file_path.to_owned(), Rc::clone(&imports));
        imports
    }

    fn does_import(&mut self, importer: &str, file_path: &str) -> bool {
        self.imports_of(importer).iter().any(|import| import.file_path == file_path)
    }

    fn circles_through(&mut self, file_path: &str) -> Vec<Circle> {
        let mut circles = Vec::new();
        for Import { file_path: second, line } in self.imports_of(file_path).iter() {
            let thirds: Vec<String> = self.imports_of(second).iter().map(|import| import.file_path.clone()).filter(|third| third != file_path).collect();
            let direct = self.does_import(second, file_path).then(|| vec![second.clone()]);
            let through_a_third = thirds.into_iter().filter(|third| self.does_import(third, file_path)).map(|third| vec![second.clone(), third]);
            circles.extend(direct.into_iter().chain(through_a_third).map(|others| {
                let mut members = [vec![file_path.to_owned()], others].concat();
                members.sort();
                Circle { file_path: file_path.to_owned(), line: *line, members }
            }));
        }
        circles
    }
}

pub fn judge(request: &Request, must_end_at: Instant, is_told: impl Fn(&str, usize) -> bool, answer: &mut Answer) {
    let mut reader = ImportReader { root: request.root, must_end_at, resolver: resolver(), imports_by_file: HashMap::new(), complaints: BTreeSet::new() };
    let mut seen = HashSet::new();
    let told = request.files.iter().flat_map(|file_path| reader.circles_through(file_path)).filter(|circle| is_told(&circle.file_path, circle.line));
    let circles: Vec<Circle> = told.filter(|circle| seen.insert(circle.members.clone())).collect();
    answer.findings.extend(circles.into_iter().map(|circle| Finding {
        linter: Linter::ImportCircles,
        code: CIRCLE_CODE.to_owned(),
        message: format!("{} import each other in a circle; move what they share into a file that imports none of them", circle.members.join(" and ")),
        path: circle.file_path,
        line: circle.line,
    }));
    for (about, complaint) in &reader.complaints {
        answer.note(request, Linter::ImportCircles, about.as_deref(), complaint);
    }
}
