use crate::file_kind::FileKinds;
use crate::language::Language;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashSet;

const KEA_BUILDER_NAMES: [&str; 15] =
    ["actions", "values", "props", "key", "selectors", "cache", "reducers", "loaders", "listeners", "defaults", "events", "sharedListeners", "forms", "subscriptions", "path"];

#[derive(Default)]
pub struct KeaShadows {
    imported_offsets: HashSet<usize>,
    exempt_parameter_offsets: HashSet<usize>,
}

struct KeaImports<'source> {
    offsets: HashSet<usize>,
    names: HashSet<&'source str>,
    kea_callers: HashSet<&'source str>,
    builder_callables: HashSet<&'source str>,
}

fn is_kea_module(source: &str) -> bool {
    let module = source.trim_matches(['\'', '"', '`']);
    module == "kea" || module.starts_with("kea-")
}

fn collect_kea_imports<'source>(tree: &'source SyntaxTree<'source>) -> KeaImports<'source> {
    let mut offsets = HashSet::new();
    let mut names = HashSet::new();
    let mut kea_callers = HashSet::new();
    let mut builder_callables = HashSet::new();
    for statement in tree.places().filter(|place| place.kind() == "import_statement") {
        let Some(module) = statement.field("source").map(|source| source.text().trim_matches(['\'', '"', '`'])).filter(|source| is_kea_module(source)) else {
            continue;
        };
        if module == "kea"
            && let Some(clause) = statement.children().find(|child| child.kind() == "import_clause")
            && let Some(default_binding) = clause.children().find(|child| child.kind() == "identifier")
        {
            kea_callers.insert(default_binding.text());
        }
        for specifier in statement.within().filter(|node| node.kind() == "import_specifier") {
            let Some(imported) = specifier.field("name") else {
                continue;
            };
            let local = specifier.field("alias").unwrap_or(imported);
            builder_callables.insert(local.text());
            if module == "kea" && imported.text() == "kea" {
                kea_callers.insert(local.text());
            }
            if specifier.field("alias").is_none() && KEA_BUILDER_NAMES.contains(&imported.text()) {
                offsets.insert(imported.start());
                names.insert(imported.text());
            }
        }
    }
    KeaImports { offsets, names, kea_callers, builder_callables }
}

fn collect_parameter_offsets(function: Place<'_>, imported_names: &HashSet<&str>, exempt_offsets: &mut HashSet<usize>) {
    let mut stack = Vec::new();
    if let Some(single) = function.field("parameter") {
        stack.push(single);
    }
    if let Some(parameters) = function.field("parameters") {
        stack.push(parameters);
    }
    while let Some(node) = stack.pop() {
        match node.kind() {
            "formal_parameters" | "rest_pattern" | "object_pattern" | "array_pattern" => {
                stack.extend(node.children().filter(|child| child.is_named()));
            }
            "required_parameter" | "optional_parameter" => stack.extend(node.field("pattern")),
            "assignment_pattern" | "object_assignment_pattern" => stack.extend(node.field("left")),
            "pair_pattern" => stack.extend(node.field("value")),
            "identifier" | "shorthand_property_identifier_pattern" if imported_names.contains(node.text()) => {
                exempt_offsets.insert(node.start());
            }
            _ => {}
        }
    }
}

fn unwrap_expression<'tree>(mut node: Place<'tree>) -> Place<'tree> {
    for _ in 0..8 {
        if node.kind() != "parenthesized_expression" {
            break;
        }
        let Some(inner) = node.children().find(|child| child.is_named()) else {
            break;
        };
        node = inner;
    }
    node
}

fn returned_expression<'tree>(function: Place<'tree>) -> Option<Place<'tree>> {
    let body = unwrap_expression(function.field("body")?);
    if body.kind() != "statement_block" {
        return Some(body);
    }
    let return_node = body.children().find(|child| child.kind() == "return_statement")?;
    return_node.children().find(|child| child.is_named()).map(unwrap_expression)
}

fn collect_selector_tuple(tuple: Place<'_>, imported_names: &HashSet<&str>, exempt_offsets: &mut HashSet<usize>) {
    for entry in tuple.children().filter(|child| matches!(child.kind(), "arrow_function" | "function_expression")) {
        collect_parameter_offsets(entry, imported_names, exempt_offsets);
        let Some(inputs) = returned_expression(entry).filter(|node| node.kind() == "array") else {
            continue;
        };
        for selector_input in inputs.children().filter(|child| matches!(child.kind(), "arrow_function" | "function_expression")) {
            collect_parameter_offsets(selector_input, imported_names, exempt_offsets);
        }
    }
}

fn collect_selector_object(object: Place<'_>, imported_names: &HashSet<&str>, exempt_offsets: &mut HashSet<usize>) {
    for pair in object.children().filter(|child| child.kind() == "pair") {
        if let Some(tuple) = pair.field("value").map(unwrap_expression).filter(|node| node.kind() == "array") {
            collect_selector_tuple(tuple, imported_names, exempt_offsets);
        }
    }
}

fn collect_builder_call(builder: Place<'_>, imports: &KeaImports<'_>, exempt_offsets: &mut HashSet<usize>) {
    let Some(callee) = builder.field("function").filter(|node| node.kind() == "identifier" && imports.builder_callables.contains(node.text())) else {
        return;
    };
    let Some(arguments) = builder.field("arguments") else {
        return;
    };
    let is_selectors = callee.text() == "selectors";
    for raw_argument in arguments.children().filter(|child| child.is_named()) {
        let argument = unwrap_expression(raw_argument);
        if matches!(argument.kind(), "arrow_function" | "function_expression") {
            collect_parameter_offsets(argument, &imports.names, exempt_offsets);
            if is_selectors && let Some(object) = returned_expression(argument).filter(|node| node.kind() == "object") {
                collect_selector_object(object, &imports.names, exempt_offsets);
            }
            continue;
        }
        if is_selectors && argument.kind() == "object" {
            collect_selector_object(argument, &imports.names, exempt_offsets);
        }
    }
}

fn collect_kea_call(call: Place<'_>, imports: &KeaImports<'_>, exempt_offsets: &mut HashSet<usize>) {
    let Some(arguments) = call.field("arguments") else {
        return;
    };
    for raw_argument in arguments.children().filter(|child| child.is_named()) {
        let argument = unwrap_expression(raw_argument);
        if argument.kind() == "array" {
            for element in argument.children().filter(|child| child.kind() == "call_expression") {
                collect_builder_call(element, imports, exempt_offsets);
            }
            continue;
        }
        if argument.kind() == "call_expression" {
            collect_builder_call(argument, imports, exempt_offsets);
        }
    }
}

fn from_tree(tree: &SyntaxTree<'_>) -> KeaShadows {
    let imports = collect_kea_imports(tree);
    if imports.offsets.is_empty() || imports.kea_callers.is_empty() {
        return KeaShadows::default();
    }
    let mut exempt_parameter_offsets = HashSet::new();
    for call in tree.places().filter(|place| place.kind() == "call_expression") {
        if call.field("function").is_some_and(|callee| callee.kind() == "identifier" && imports.kea_callers.contains(callee.text())) {
            collect_kea_call(call, &imports, &mut exempt_parameter_offsets);
        }
    }
    KeaShadows { imported_offsets: imports.offsets, exempt_parameter_offsets }
}

impl KeaShadows {
    pub fn in_source(language: Language, text: &str) -> Self {
        if !matches!(language, Language::TypeScript | Language::Tsx) || !text.contains("kea") {
            return Self::default();
        }
        let Some(grammar) = language.grammar() else {
            return Self::default();
        };
        SyntaxTree::read(text, &grammar, &FileKinds::unnamed(), from_tree).unwrap_or_default()
    }

    pub fn is_exempt(&self, offset: Option<usize>, outer_offset: Option<usize>) -> bool {
        let (Some(inner), Some(outer)) = (offset, outer_offset) else {
            return false;
        };
        self.imported_offsets.contains(&outer) && self.exempt_parameter_offsets.contains(&inner)
    }
}
