use super::{Answer, Finding, NoteScope, Request};
use crate::file_kind::{FileKind, FileKinds};
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::Language;
use crate::linters::Linter;
use crate::module_paths::script_resolver;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::{Lines, read_regular_file};
use oxc_resolver::{ResolveError, Resolver};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

const READ_EXTENSIONS: [&str; 8] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];
const TYPE_POSITIONS: [&str; 3] = ["import_statement", "type_query", "nested_type_identifier"];
const CIRCLE_CODE: &str = "house(no-import-circle)";
const MAX_CIRCLES: usize = 10_000;
const MAX_CIRCLE_DEPTH: usize = 12;
const MAX_BFS_VISITED: usize = 256;

#[derive(Clone)]
struct Import {
    file_path: String,
    line: usize,
}

#[derive(Default)]
struct FileImports {
    list: Vec<Import>,
    targets: HashSet<String>,
}

struct ImportReader<'request> {
    root: &'request Path,
    compared_roots: &'request [&'request Path],
    must_end_at: Instant,
    timed_out: bool,
    resolver: Resolver,
    imports_by_file: HashMap<String, Rc<FileImports>>,
    complaints: BTreeSet<(NoteScope, String)>,
    seen: HashSet<Vec<String>>,
    circles: Vec<Circle>,
}

struct Circle {
    file_path: String,
    line: usize,
    members: Vec<String>,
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
                let relative = std::iter::once(self.root).chain(self.compared_roots.iter().copied()).find_map(|root| resolution.path().strip_prefix(root).ok())?;
                let file_path = relative.to_str()?.to_owned();
                (!file_path.contains("node_modules")).then_some(file_path)
            }
            Err(failure @ (ResolveError::TsconfigLoadFailed { .. } | ResolveError::TsconfigCircularExtend(_))) => {
                self.complaints.insert((NoteScope::Everything, failure.to_string()));
                None
            }
            Err(_) => None,
        }
    }

    fn read_imports(&mut self, file_path: &str) -> Vec<Import> {
        let importer = self.root.join(file_path);
        let is_read = READ_EXTENSIONS.iter().any(|extension| importer.extension().is_some_and(|written| written.eq_ignore_ascii_case(extension)));
        let Some(text) = is_read.then(|| read_regular_file(&importer, MAX_JUDGED_BYTES)).flatten() else {
            return Vec::new();
        };
        let kinds = FileKinds::of_path(file_path).with_header_of(&text);
        let Some(grammar) = Language::of_file(file_path, &text).and_then(Language::grammar).filter(|_| !kinds.include(FileKind::Generated)) else {
            return Vec::new();
        };
        let Some(written) = SyntaxTree::read(&text, &grammar, &kinds, runtime_imports) else {
            self.complaints.insert((NoteScope::Path(file_path.to_owned()), format!("{file_path} cannot be parsed")));
            return Vec::new();
        };
        let mut imports: Vec<Import> = Vec::new();
        for (specifier, line) in written {
            let imported = self.resolved(&importer, &specifier).filter(|imported| imported != file_path && !imports.iter().any(|known| known.file_path == *imported));
            imports.extend(imported.map(|imported_path| Import { file_path: imported_path, line }));
        }
        imports
    }

    fn is_stopped(&mut self) -> bool {
        if self.timed_out || Instant::now() > self.must_end_at {
            self.timed_out = true;
            self.complaints.insert((NoteScope::Everything, "it took too long".to_owned()));
            return true;
        }
        if self.circles.len() >= MAX_CIRCLES {
            self.complaints.insert((NoteScope::Advisory, "it found too many import circles".to_owned()));
            return true;
        }
        false
    }

    fn imports_of(&mut self, file_path: &str) -> Rc<FileImports> {
        if let Some(known) = self.imports_by_file.get(file_path) {
            return Rc::clone(known);
        }
        if self.is_stopped() {
            return Rc::default();
        }
        let list = self.read_imports(file_path);
        let targets = list.iter().map(|import| import.file_path.clone()).collect();
        let imports = Rc::new(FileImports { list, targets });
        self.imports_by_file.insert(file_path.to_owned(), Rc::clone(&imports));
        imports
    }

    fn record_circle(&mut self, file_path: &str, line: usize, mut members: Vec<String>) {
        members.sort();
        if self.seen.insert(members.clone()) {
            self.circles.push(Circle { file_path: file_path.to_owned(), line, members });
        }
    }

    fn reconstruct_circle(start: &str, last: &str, previous: &HashMap<String, String>) -> Vec<String> {
        let mut members = vec![last.to_owned()];
        let mut current = last;
        for _ in 0..=MAX_CIRCLE_DEPTH {
            let Some(parent) = previous.get(current) else {
                break;
            };
            members.push(parent.clone());
            if parent == start {
                break;
            }
            current = parent;
        }
        members
    }

    fn enqueue_next(file_path: &str, current: &str, depth: usize, imports: &[Import], state: (&mut HashMap<String, String>, &mut VecDeque<(String, usize)>, &mut usize)) {
        let (previous, queue, visited) = state;
        for next in imports {
            if *visited >= MAX_BFS_VISITED {
                return;
            }
            if next.file_path != file_path && !previous.contains_key(&next.file_path) {
                previous.insert(next.file_path.clone(), current.to_owned());
                queue.push_back((next.file_path.clone(), depth + 1));
                *visited += 1;
            }
        }
    }

    fn collect_from_import(&mut self, file_path: &str, second: &str, line: usize) {
        let mut queue = VecDeque::from([(second.to_owned(), 1_usize)]);
        let mut previous = HashMap::from([(second.to_owned(), file_path.to_owned())]);
        let mut visited = 1_usize;
        while let Some((current, depth)) = queue.pop_front() {
            if self.is_stopped() {
                return;
            }
            let imports = self.imports_of(&current);
            if imports.targets.contains(file_path) {
                let members = Self::reconstruct_circle(file_path, &current, &previous);
                self.record_circle(file_path, line, members);
                return;
            }
            if depth < MAX_CIRCLE_DEPTH {
                Self::enqueue_next(file_path, &current, depth, &imports.list, (&mut previous, &mut queue, &mut visited));
            }
        }
    }

    fn collect_circles(&mut self, file_path: &str, is_told: &impl Fn(&str, usize) -> bool) {
        let first_imports = self.imports_of(file_path);
        for Import { file_path: second, line } in &first_imports.list {
            if self.is_stopped() {
                return;
            }
            if is_told(file_path, *line) {
                self.collect_from_import(file_path, second, *line);
            }
        }
    }
}

pub fn judge(request: &Request, must_end_at: Instant, is_told: impl Fn(&str, usize) -> bool, answer: &mut Answer) {
    let mut reader = ImportReader {
        root: request.root,
        compared_roots: request.compared_roots,
        must_end_at,
        timed_out: false,
        resolver: script_resolver(),
        imports_by_file: HashMap::new(),
        complaints: BTreeSet::new(),
        seen: HashSet::new(),
        circles: Vec::new(),
    };
    for file_path in request.files {
        if reader.is_stopped() {
            break;
        }
        reader.collect_circles(file_path, &is_told);
    }
    answer.findings.extend(reader.circles.into_iter().map(|circle| Finding {
        linter: Linter::ImportCircles,
        code: CIRCLE_CODE.to_owned(),
        message: format!("{} import each other in a circle; move what they share into a file that imports none of them", circle.members.join(" and ")),
        path: circle.file_path,
        line: circle.line,
        offset: None,
        outer_offset: None,
    }));
    for (scope, complaint) in reader.complaints {
        answer.note_about(request, Linter::ImportCircles, scope, &complaint);
    }
}
