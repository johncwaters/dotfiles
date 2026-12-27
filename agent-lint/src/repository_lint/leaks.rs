use super::Finding;
use crate::file_kind::FileKinds;
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::{Language, extension_of};
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::{Lines, read_regular_file};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

const LEAKED_ANY_CODES: [&str; 5] =
    ["typescript(no-unsafe-argument)", "typescript(no-unsafe-assignment)", "typescript(no-unsafe-call)", "typescript(no-unsafe-member-access)", "typescript(no-unsafe-return)"];
const TYPED_EXTENSIONS: [&str; 4] = ["ts", "tsx", "mts", "cts"];
const COMPILER_CODE_OPENING: &str = "typescript(TS";
const IMPORT_UNRESOLVED_CODES: [&str; 8] = ["2305", "2306", "2307", "2688", "2732", "2792", "2882", "7016"];
const UNRESOLVED_NAME_CODES: [&str; 2] = ["2304", "2503"];
const ENV_UNRESOLVED_CODES: [&str; 7] = ["2318", "2580", "2583", "2584", "2591", "2592", "2593"];
const CASCADING_TS_CODES: [&str; 9] = ["7005", "7006", "7019", "7031", "7034", "2322", "2339", "2345", "2571"];
const WORDS_FOR_AN_ERROR_TYPE: [&str; 4] = ["error typed", "`error` type", "of type error", "error array type"];
const LEAF_STATEMENT_KINDS: [&str; 10] = [
    "expression_statement",
    "return_statement",
    "throw_statement",
    "lexical_declaration",
    "variable_declaration",
    "if_statement",
    "while_statement",
    "for_statement",
    "for_in_statement",
    "switch_statement",
];

#[derive(Default)]
struct TaintedLines {
    ts_lines: HashSet<usize>,
    any_lines: HashSet<usize>,
}

pub struct UnresolvedContext {
    pub whole_file_unresolved: HashSet<String>,
    pub missing_package_paths: HashSet<String>,
    import_tainted: HashMap<String, TaintedLines>,
}

pub fn is_leaked_any(code: &str) -> bool {
    LEAKED_ANY_CODES.contains(&code)
}

pub fn is_compiler_error(code: &str) -> bool {
    compiler_number(code).is_some()
}

fn without_listed_types(message: &str) -> String {
    match (message.find('['), message.rfind(']')) {
        (Some(start), Some(end)) if start < end => format!("{}{}", &message[..start], &message[end + 1..]),
        _ => message.to_owned(),
    }
}

pub fn is_error_typed(finding: &Finding) -> bool {
    let message = without_listed_types(&finding.message);
    is_leaked_any(&finding.code) && WORDS_FOR_AN_ERROR_TYPE.iter().any(|words| message.contains(words))
}

fn compiler_number(code: &str) -> Option<&str> {
    code.strip_prefix(COMPILER_CODE_OPENING)?.strip_suffix(')')
}

fn declared_packages(package_file: &Path) -> Vec<String> {
    let package: Value = std::fs::read_to_string(package_file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let declared = ["dependencies", "devDependencies"].into_iter().filter_map(|group| package[group].as_object());
    declared.flat_map(|group| group.keys().cloned()).collect()
}

pub fn has_a_missing_package(root: &Path, file_path: &str) -> bool {
    let folders: Vec<_> = Path::new(file_path).ancestors().skip(1).map(|folder| root.join(folder)).collect();
    let package_file = folders.iter().map(|folder| folder.join("package.json")).find(|candidate| candidate.exists());
    let is_installed = |package: &String| folders.iter().any(|folder| folder.join("node_modules").join(package).exists());
    package_file.is_some_and(|known| declared_packages(&known).iter().any(|package| !is_installed(package)))
}

fn collect_import_names(statement: Place<'_>, names: &mut HashSet<String>) {
    for inner in statement.within() {
        if matches!(inner.kind(), "import_clause" | "namespace_import") {
            names.extend(inner.children().filter(|child| child.kind() == "identifier").map(|child| child.text().to_owned()));
        }
        if inner.kind() == "import_specifier"
            && let Some(bound) = inner.field("alias").or_else(|| inner.field("name"))
        {
            names.insert(bound.text().to_owned());
        }
    }
}

fn imported_names_on_lines(tree: &SyntaxTree, bad_lines: &HashSet<usize>) -> HashSet<String> {
    let lines = Lines::of(tree.text);
    let mut names = HashSet::new();
    for place in tree.places().filter(|place| place.kind() == "import_statement") {
        let start_line = lines.number_of(place.start()) + 1;
        let end_line = lines.number_of(place.range().end.saturating_sub(1)) + 1;
        if (start_line..=end_line).any(|line| bad_lines.contains(&line)) {
            collect_import_names(place, &mut names);
        }
    }
    names
}

const MAX_TAINT_PLACES: usize = 256;

fn is_shadowed_at(name: &str, offset: usize, shadowed: &HashMap<String, Vec<Range<usize>>>) -> bool {
    shadowed.get(name).is_some_and(|ranges| ranges.iter().any(|range| range.contains(&offset)))
}

fn collect_shadowed_ranges(tree: &SyntaxTree, imported: &HashSet<String>) -> HashMap<String, Vec<Range<usize>>> {
    let mut shadowed: HashMap<String, Vec<Range<usize>>> = HashMap::new();
    for place in tree.places() {
        if matches!(place.kind(), "function_declaration" | "function_expression" | "arrow_function" | "method_definition") {
            let mut params = HashSet::new();
            if let Some(single) = place.field("parameter").filter(|node| node.kind() == "identifier") {
                params.insert(single.text().to_owned());
            }
            for param in place.field("parameters").into_iter().flat_map(Place::children).filter(|child| child.is_named()) {
                bound_identifiers(param.field("pattern").unwrap_or(param), &mut params);
            }
            for name in params.into_iter().filter(|name| imported.contains(name)) {
                shadowed.entry(name).or_default().push(place.range());
            }
        }
        if place.kind() == "variable_declarator"
            && let Some(block) = place.parent().and_then(Place::parent).filter(|parent| parent.kind() == "statement_block")
            && let Some(pattern) = place.field("name")
        {
            let mut locals = HashSet::new();
            bound_identifiers(pattern, &mut locals);
            for name in locals.into_iter().filter(|name| imported.contains(name)) {
                shadowed.entry(name).or_default().push(block.range());
            }
        }
    }
    shadowed
}

fn touches_outside_blocks(root: Place<'_>, names: &HashSet<String>, shadowed: &HashMap<String, Vec<Range<usize>>>) -> bool {
    if names.is_empty() {
        return false;
    }
    let mut skipped_until = 0;
    for place in root.within().take(MAX_TAINT_PLACES) {
        if place.start() < skipped_until {
            continue;
        }
        if place.id() != root.id() && matches!(place.kind(), "statement_block" | "class_body") {
            skipped_until = place.range().end;
            continue;
        }
        if matches!(place.kind(), "identifier" | "type_identifier") && names.contains(place.text()) && !is_shadowed_at(place.text(), place.start(), shadowed) {
            return true;
        }
    }
    false
}

fn bound_identifiers(pattern: Place<'_>, target: &mut HashSet<String>) {
    for place in pattern.within() {
        if matches!(place.kind(), "identifier" | "shorthand_property_identifier_pattern") {
            target.insert(place.text().to_owned());
        }
    }
}

fn unannotated_param_names(function: Place<'_>, target: &mut HashSet<String>) {
    if let Some(single) = function.field("parameter").filter(|node| node.kind() == "identifier") {
        target.insert(single.text().to_owned());
    }
    let Some(params) = function.field("parameters") else {
        return;
    };
    for param in params.children().filter(|child| child.is_named()) {
        if param.kind() == "identifier" {
            target.insert(param.text().to_owned());
            continue;
        }
        let is_untyped = matches!(param.kind(), "required_parameter" | "optional_parameter") && param.field("type").is_none() && !param.children().any(|child| child.kind() == "type_annotation");
        if is_untyped && let Some(pattern) = param.field("pattern") {
            bound_identifiers(pattern, target);
        }
    }
}

fn propagate_declarator_taint(place: Place<'_>, ts_names: &mut HashSet<String>, any_names: &mut HashSet<String>, shadowed: &HashMap<String, Vec<Range<usize>>>) {
    let type_touches = place.field("type").is_some_and(|kind| touches_outside_blocks(kind, ts_names, shadowed));
    let value_touches = place.field("value").is_some_and(|value| touches_outside_blocks(value, ts_names, shadowed));
    let value_touches_any = place.field("value").is_some_and(|value| touches_outside_blocks(value, any_names, shadowed));
    if (type_touches || value_touches)
        && let Some(name) = place.field("name")
    {
        bound_identifiers(name, ts_names);
    }
    if value_touches_any && let Some(name) = place.field("name") {
        bound_identifiers(name, any_names);
    }
    if type_touches && let Some(value) = place.field("value").filter(|node| matches!(node.kind(), "arrow_function" | "function_expression")) {
        unannotated_param_names(value, any_names);
        unannotated_param_names(value, ts_names);
    }
}

fn propagate_call_taint(place: Place<'_>, ts_names: &mut HashSet<String>, any_names: &mut HashSet<String>, shadowed: &HashMap<String, Vec<Range<usize>>>) {
    if !place.field("function").is_some_and(|callee| touches_outside_blocks(callee, ts_names, shadowed)) {
        return;
    }
    let Some(arguments) = place.field("arguments") else {
        return;
    };
    for argument in arguments.children().filter(|child| matches!(child.kind(), "arrow_function" | "function_expression")) {
        unannotated_param_names(argument, any_names);
        unannotated_param_names(argument, ts_names);
    }
}

fn propagate_parameter_taint(place: Place<'_>, ts_names: &mut HashSet<String>, shadowed: &HashMap<String, Vec<Range<usize>>>) {
    if !place.children().any(|child| child.kind() == "type_annotation" && touches_outside_blocks(child, ts_names, shadowed)) {
        return;
    }
    if let Some(pattern) = place.field("pattern") {
        bound_identifiers(pattern, ts_names);
    }
}

fn propagate_tainted_names(tree: &SyntaxTree, ts_names: &mut HashSet<String>, any_names: &mut HashSet<String>, shadowed: &HashMap<String, Vec<Range<usize>>>) {
    for _ in 0..2 {
        for place in tree.places() {
            match place.kind() {
                "variable_declarator" => propagate_declarator_taint(place, ts_names, any_names, shadowed),
                "call_expression" => propagate_call_taint(place, ts_names, any_names, shadowed),
                "required_parameter" | "optional_parameter" => propagate_parameter_taint(place, ts_names, shadowed),
                _ => {}
            }
        }
    }
}

fn header_range_of(statement: Place<'_>) -> Range<usize> {
    let first_block_start = statement.within().skip(1).take(MAX_TAINT_PLACES).find(|place| matches!(place.kind(), "statement_block" | "class_body")).map(Place::start);
    let end = first_block_start.unwrap_or_else(|| statement.range().end).max(statement.start() + 1);
    statement.start()..end
}

fn mark_lines(lines: &Lines, range: Range<usize>, target: &mut HashSet<usize>) {
    let first_line = lines.number_of(range.start) + 1;
    let last_line = lines.number_of(range.end.saturating_sub(1)) + 1;
    target.extend(first_line..=last_line);
}

fn tainted_lines_in_file(root: &Path, file_path: &str, bad_import_lines: &HashSet<usize>) -> Option<TaintedLines> {
    let full = root.join(file_path);
    let Some(text) = read_regular_file(&full, MAX_JUDGED_BYTES) else {
        return Some(TaintedLines::default());
    };
    let kinds = FileKinds::of_path(file_path);
    let Some(grammar) = Language::of_file(file_path, &text).and_then(Language::grammar) else {
        return Some(TaintedLines::default());
    };
    SyntaxTree::read(&text, &grammar, &kinds, |tree| {
        let mut ts_names = imported_names_on_lines(tree, bad_import_lines);
        if ts_names.is_empty() {
            return TaintedLines::default();
        }
        let shadowed = collect_shadowed_ranges(tree, &ts_names);
        let mut any_names = HashSet::new();
        propagate_tainted_names(tree, &mut ts_names, &mut any_names, &shadowed);
        let lines = Lines::of(tree.text);
        let mut tainted = TaintedLines::default();
        for place in tree.places().filter(|place| LEAF_STATEMENT_KINDS.contains(&place.kind())) {
            let range = header_range_of(place);
            if touches_outside_blocks(place, &ts_names, &shadowed) {
                mark_lines(&lines, range.clone(), &mut tainted.ts_lines);
            }
            if touches_outside_blocks(place, &any_names, &shadowed) {
                mark_lines(&lines, range, &mut tainted.any_lines);
            }
        }
        tainted
    })
}

pub fn analyze_unresolved(root: &Path, findings: &[Finding]) -> UnresolvedContext {
    let mut whole_file_unresolved = HashSet::new();
    let mut missing_package_paths = HashSet::new();
    let mut bad_import_lines_by_file: HashMap<String, HashSet<usize>> = HashMap::new();
    let mut typed_files = HashSet::new();
    for finding in findings {
        if is_leaked_any(&finding.code) || is_compiler_error(&finding.code) {
            typed_files.insert(finding.path.clone());
        }
        if let Some(number) = compiler_number(&finding.code) {
            if IMPORT_UNRESOLVED_CODES.contains(&number) {
                bad_import_lines_by_file.entry(finding.path.clone()).or_default().insert(finding.line);
            }
            if ENV_UNRESOLVED_CODES.contains(&number) {
                whole_file_unresolved.insert(finding.path.clone());
            }
        }
    }
    for file_path in typed_files {
        if has_a_missing_package(root, &file_path) {
            missing_package_paths.insert(file_path.clone());
            whole_file_unresolved.insert(file_path);
        }
    }
    let mut import_tainted = HashMap::new();
    for (file_path, bad_lines) in bad_import_lines_by_file {
        if whole_file_unresolved.contains(&file_path) {
            continue;
        }
        match tainted_lines_in_file(root, &file_path, &bad_lines) {
            Some(tainted) => {
                import_tainted.insert(file_path, tainted);
            }
            None => {
                whole_file_unresolved.insert(file_path);
            }
        }
    }
    UnresolvedContext { whole_file_unresolved, missing_package_paths, import_tainted }
}

pub fn is_typed_file(file_path: &str) -> bool {
    extension_of(file_path).is_some_and(|extension| TYPED_EXTENSIONS.contains(&extension.as_str()))
}

impl UnresolvedContext {
    fn is_ts_tainted(&self, finding: &Finding) -> bool {
        self.import_tainted.get(&finding.path).is_some_and(|tainted| tainted.ts_lines.contains(&finding.line))
    }

    fn is_any_tainted(&self, finding: &Finding) -> bool {
        self.import_tainted.get(&finding.path).is_some_and(|tainted| tainted.any_lines.contains(&finding.line))
    }

    pub fn is_proven(&self, finding: &Finding) -> bool {
        if let Some(number) = compiler_number(&finding.code) {
            let is_syntax_error = number.len() == 4 && number.starts_with('1');
            if is_syntax_error || !is_typed_file(&finding.path) || self.whole_file_unresolved.contains(&finding.path) {
                return false;
            }
            if IMPORT_UNRESOLVED_CODES.contains(&number) || UNRESOLVED_NAME_CODES.contains(&number) || ENV_UNRESOLVED_CODES.contains(&number) {
                return false;
            }
            if CASCADING_TS_CODES.contains(&number) && self.is_ts_tainted(finding) {
                return false;
            }
            return true;
        }
        if !is_leaked_any(&finding.code) {
            return true;
        }
        is_typed_file(&finding.path) && !is_error_typed(finding) && !self.whole_file_unresolved.contains(&finding.path) && !self.is_any_tainted(finding)
    }
}
