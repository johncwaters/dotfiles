use super::growths::NO_SHADOW_CODE;
use crate::file_kind::FileKinds;
use crate::language::{Language, extension_of};
use crate::source::markup;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashSet;
use std::ops::Range;

const NO_UNUSED_EXPRESSIONS_CODE: &str = "eslint(no-unused-expressions)";
const REACTIVE_EFFECT_CALLS: [&str; 4] = ["computed", "watchEffect", "watchPostEffect", "watchSyncEffect"];
const VUE_PACKAGES: [&str; 4] = ["vue", "vue-demi", "#imports", "@vue/"];

#[derive(Default)]
pub struct OxlintContext {
    type_param_ranges: Vec<Range<usize>>,
    reactive_value_starts: Vec<usize>,
}

pub fn needs_ast_context(code: &str) -> bool {
    matches!(code, NO_SHADOW_CODE | NO_UNUSED_EXPRESSIONS_CODE)
}

fn is_vue_module(source: &str) -> bool {
    let trimmed = source.trim().trim_matches(['"', '\'']);
    VUE_PACKAGES.iter().any(|package| if package.ends_with('/') { trimmed.starts_with(package) } else { trimmed == *package })
}

struct VueImports<'source> {
    is_vue_file: bool,
    namespaces: HashSet<&'source str>,
}

fn collect_vue_imports<'source>(tree: &'source SyntaxTree<'source>, is_vue_extension: bool) -> VueImports<'source> {
    let mut is_vue_file = is_vue_extension;
    let mut namespaces = HashSet::new();
    for statement in tree.places().filter(|place| place.kind() == "import_statement") {
        let Some(source) = statement.field("source") else {
            continue;
        };
        if !is_vue_module(source.text()) {
            continue;
        }
        is_vue_file = true;
        for ns in statement.within().filter(|node| node.kind() == "namespace_import") {
            if let Some(ident) = ns.children().find(|child| child.kind() == "identifier") {
                namespaces.insert(ident.text());
            }
        }
    }
    VueImports { is_vue_file, namespaces }
}

fn unwrap_value_expr(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        if !matches!(current.kind(), "parenthesized_expression" | "non_null_expression") {
            break;
        }
        let Some(inner) = current.children().find(|child| child.is_named()) else {
            break;
        };
        current = inner;
    }
    current
}

fn is_simple_ref_receiver(receiver: Place<'_>) -> bool {
    let mut current = receiver;
    for _ in 0..16 {
        current = unwrap_value_expr(current);
        match current.kind() {
            "identifier" | "this" => return true,
            "member_expression" => {
                let Some(object) = current.field("object") else {
                    return false;
                };
                current = object;
            }
            "subscript_expression" => {
                let Some(index) = current.field("index").map(unwrap_value_expr) else {
                    return false;
                };
                if !matches!(index.kind(), "identifier" | "number" | "string") {
                    return false;
                }
                let Some(object) = current.field("object") else {
                    return false;
                };
                current = object;
            }
            _ => return false,
        }
    }
    false
}

fn ref_value_expr_start(statement: Place<'_>) -> Option<usize> {
    if statement.kind() != "expression_statement" {
        return None;
    }
    let expression = statement.children().find(|child| child.is_named() && child.kind() != "comment")?;
    let inner = unwrap_value_expr(expression);
    if inner.kind() == "member_expression" && inner.field("property").is_some_and(|property| property.text() == "value") && inner.field("object").is_some_and(is_simple_ref_receiver) {
        return Some(expression.start());
    }
    None
}

fn vue_callee_name<'source>(call: Place<'source>, vue: &VueImports<'_>) -> Option<&'source str> {
    let callee = call.field("function")?;
    match callee.kind() {
        "identifier" => Some(callee.text()),
        "member_expression" => callee.field("object").filter(|object| object.kind() == "identifier" && vue.namespaces.contains(object.text())).and_then(|_| callee.field("property").map(Place::text)),
        _ => None,
    }
}

fn is_computed_getter_method(function: Place<'_>, vue: &VueImports<'_>) -> bool {
    if !vue.is_vue_file {
        return false;
    }
    let is_get = match function.kind() {
        "method_definition" => function.field("name").is_some_and(|name| name.text() == "get"),
        "arrow_function" | "function_expression" => function.parent().filter(|node| node.kind() == "pair").and_then(|pair| pair.field("key")).is_some_and(|key| key.text() == "get"),
        _ => false,
    };
    if !is_get {
        return false;
    }
    let holder = if function.kind() == "method_definition" { function.parent() } else { function.parent().and_then(Place::parent) };
    let Some(object) = holder.filter(|node| node.kind() == "object") else {
        return false;
    };
    let Some(call) = object.parent().filter(|node| node.kind() == "arguments").and_then(Place::parent).filter(|node| node.kind() == "call_expression") else {
        return false;
    };
    vue_callee_name(call, vue) == Some("computed")
}

fn is_reactive_callback(function: Place<'_>, vue: &VueImports<'_>) -> bool {
    if !vue.is_vue_file {
        return false;
    }
    if is_computed_getter_method(function, vue) {
        return true;
    }
    if !matches!(function.kind(), "arrow_function" | "function_expression") {
        return false;
    }
    let Some(arguments) = function.parent().filter(|node| node.kind() == "arguments") else {
        return false;
    };
    let Some(call) = arguments.parent().filter(|node| node.kind() == "call_expression") else {
        return false;
    };
    let Some(name) = vue_callee_name(call, vue) else {
        return false;
    };
    if REACTIVE_EFFECT_CALLS.contains(&name) {
        return true;
    }
    name == "watch" && arguments.children().find(|child| child.is_named() && child.kind() != "comment") == Some(function)
}

fn is_variance_keyword(text: &str) -> bool {
    matches!(text, "in" | "out" | "const")
}

fn collect_variance_error_params(error_node: Place<'_>, is_expecting: &mut bool, ranges: &mut Vec<Range<usize>>) {
    for node in error_node.within() {
        let text = node.text();
        if text == "," {
            *is_expecting = true;
            continue;
        }
        if matches!(text, "extends" | "=") {
            *is_expecting = false;
            continue;
        }
        if *is_expecting && matches!(node.kind(), "type_identifier" | "identifier") && !is_variance_keyword(text) {
            ranges.push(node.range());
            *is_expecting = false;
        }
    }
}

fn record_type_parameter(child: Place<'_>, is_expecting: &mut bool, ranges: &mut Vec<Range<usize>>) {
    let Some(name) = child.field("name") else {
        return;
    };
    if !is_variance_keyword(name.text()) {
        ranges.push(name.range());
        *is_expecting = false;
        return;
    }
    *is_expecting = true;
    for inner in child.children().filter(|node| node.kind() == "ERROR") {
        collect_variance_error_params(inner, is_expecting, ranges);
    }
}

fn collect_type_parameters(type_params: Place<'_>, ranges: &mut Vec<Range<usize>>) {
    let mut is_expecting = true;
    for child in type_params.children() {
        if child.kind() == "," {
            is_expecting = true;
            continue;
        }
        if child.kind() == "type_parameter" {
            record_type_parameter(child, &mut is_expecting, ranges);
            continue;
        }
        if child.kind() == "ERROR" {
            collect_variance_error_params(child, &mut is_expecting, ranges);
        }
    }
}

fn record_reactive_value(statement: Place<'_>, starts: &mut Vec<usize>) {
    let Some(expr_start) = ref_value_expr_start(statement) else {
        return;
    };
    starts.push(statement.start());
    if expr_start != statement.start() {
        starts.push(expr_start);
    }
}

fn collect_from_tree(tree: &SyntaxTree<'_>, is_vue_extension: bool) -> OxlintContext {
    let vue = collect_vue_imports(tree, is_vue_extension);
    let mut context = OxlintContext::default();
    let mut function_stack: Vec<(usize, bool)> = Vec::new();
    for place in tree.places() {
        while function_stack.pop_if(|(end, _)| *end <= place.start()).is_some() {}
        match place.kind() {
            "type_parameters" => collect_type_parameters(place, &mut context.type_param_ranges),
            "mapped_type_clause" => context.type_param_ranges.extend(place.field("name").map(Place::range)),
            "infer_type" => context.type_param_ranges.extend(place.children().find(|child| child.kind() == "type_identifier").map(Place::range)),
            "arrow_function" | "function_expression" | "method_definition" | "function_declaration" | "generator_function_declaration" | "generator_function" => {
                function_stack.push((place.range().end, is_reactive_callback(place, &vue)));
            }
            "expression_statement" if function_stack.last().is_some_and(|(_, is_reactive)| *is_reactive) => {
                record_reactive_value(place, &mut context.reactive_value_starts);
            }
            _ => {}
        }
    }
    context.type_param_ranges.sort_by_key(|range| (range.start, range.end));
    context.reactive_value_starts.sort_unstable();
    context.reactive_value_starts.dedup();
    context
}

fn contains_offset(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
}

impl OxlintContext {
    pub fn of(file_path: &str, language: Language, text: &str) -> Self {
        let (source, script_language) = if markup::is_markup(language) {
            (markup::scripts_with_offsets(text, language), markup::script_language(text))
        } else {
            (text.to_owned(), if language == Language::Tsx { Language::Tsx } else { Language::TypeScript })
        };
        let Some(grammar) = script_language.grammar() else {
            return Self::default();
        };
        let is_vue_extension = extension_of(file_path).as_deref() == Some("vue");
        SyntaxTree::read(&source, &grammar, &FileKinds::unnamed(), |tree| collect_from_tree(tree, is_vue_extension)).unwrap_or_default()
    }

    pub fn skips(&self, code: &str, offset: Option<usize>) -> bool {
        let Some(byte_offset) = offset else {
            return false;
        };
        match code {
            NO_SHADOW_CODE => contains_offset(&self.type_param_ranges, byte_offset),
            NO_UNUSED_EXPRESSIONS_CODE => self.reactive_value_starts.binary_search(&byte_offset).is_ok(),
            _ => false,
        }
    }
}
