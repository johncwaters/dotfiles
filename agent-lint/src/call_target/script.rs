use super::script_resolve::{
    FUNCTION_KINDS, MAX_TOTAL_STRINGS_BYTES, MAX_WORK, OpenScope, ResolveStep, ScriptBinding, ScriptState, apply_step, collect_structure, named_arguments, parameter_specs_of, unquote_script,
    unwrap_transparent,
};
use super::{ResolvedCall, Target};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashSet;
use std::rc::Rc;

const SCOPE_KINDS: [&str; 11] = [
    "program",
    "statement_block",
    "function_declaration",
    "generator_function_declaration",
    "function_expression",
    "generator_function",
    "arrow_function",
    "method_definition",
    "for_statement",
    "for_in_statement",
    "catch_clause",
];

#[derive(Clone)]
pub struct ScriptExport {
    pub offset: usize,
    pub target: Target,
    pub alias: Option<String>,
}

#[derive(Clone)]
pub struct ScriptAlias {
    pub offset: usize,
    pub target: Target,
    pub local_name: String,
    pub is_type_cast: bool,
}

pub struct ScriptTargets<'tree> {
    pub calls: Vec<ResolvedCall<'tree>>,
    pub exports: Vec<ScriptExport>,
    pub aliases: Vec<ScriptAlias>,
}

fn close_before(state: &mut ScriptState, offset: usize) {
    while let Some(ended) = state.scopes.pop_if(|scope| scope.end <= offset) {
        ended.names.into_iter().for_each(|name| {
            state.bindings.get_mut(&name).and_then(Vec::pop);
        });
        ended.string_names.into_iter().for_each(|name| {
            state.strings.get_mut(&name).and_then(Vec::pop);
        });
    }
    while state.owners.pop_if(|(_, end)| *end <= offset).is_some() {}
}

fn bind(state: &mut ScriptState, name: String, binding: ScriptBinding) {
    state.bindings.entry(name.clone()).or_default().push(binding);
    if let Some(scope) = state.scopes.last_mut() {
        scope.names.push(name);
    }
}

fn bind_string(state: &mut ScriptState, name: String, text: Option<String>) {
    let kept = text.filter(|value| {
        let next = state.total_string_bytes.saturating_add(value.len());
        if next > MAX_TOTAL_STRINGS_BYTES {
            return false;
        }
        state.total_string_bytes = next;
        true
    });
    state.strings.entry(name.clone()).or_default().push(kept);
    if let Some(scope) = state.scopes.last_mut() {
        scope.string_names.push(name);
    }
}

fn bind_import(state: &mut ScriptState, statement: Place<'_>, aliases: &mut Vec<ScriptAlias>) {
    let Some(module) = statement.field("source").and_then(|source| unquote_script(source.text())) else {
        return;
    };
    for place in statement.within() {
        bind_import_node(state, place, &module, aliases);
    }
}

fn specifier_name(node: Place<'_>) -> String {
    if node.kind() == "string" {
        return unquote_script(node.text()).unwrap_or_else(|| node.text().to_owned());
    }
    node.text().to_owned()
}

fn bind_import_node(state: &mut ScriptState, place: Place<'_>, module: &str, aliases: &mut Vec<ScriptAlias>) {
    if matches!(place.kind(), "import_clause" | "namespace_import") {
        if let Some(name) = place.children().find(|child| child.kind() == "identifier") {
            bind(state, name.text().to_owned(), ScriptBinding::Resolved(Target::Imported { module: module.to_owned(), path: Vec::new() }));
        }
        return;
    }
    let Some(imported) = (place.kind() == "import_specifier").then(|| place.field("name")).flatten() else {
        return;
    };
    let exported_name = specifier_name(imported);
    let local_name = place.field("alias").map_or_else(|| exported_name.clone(), |alias| alias.text().to_owned());
    let target = Target::Imported { module: module.to_owned(), path: vec![exported_name] };
    if place.field("alias").is_some() {
        aliases.push(ScriptAlias { offset: imported.start(), target: target.clone(), local_name: local_name.clone(), is_type_cast: false });
    }
    bind(state, local_name, ScriptBinding::Resolved(target));
}

fn record_export(state: &ScriptState, statement: Place<'_>, exports: &mut Vec<ScriptExport>) {
    let module = statement.field("source").and_then(|source| unquote_script(source.text()));
    for specifier in statement.within().filter(|place| place.kind() == "export_specifier") {
        let Some(exported) = specifier.field("name") else {
            continue;
        };
        let alias = specifier.field("alias").map(specifier_name);
        if let Some(source_module) = &module {
            let target = Target::Imported { module: source_module.clone(), path: vec![specifier_name(exported)] };
            exports.push(ScriptExport { offset: exported.start(), target, alias });
            continue;
        }
        if let Some(ScriptBinding::Resolved(target)) = state.bindings.get(exported.text()).and_then(|stack| stack.last()) {
            exports.push(ScriptExport { offset: exported.start(), target: target.clone(), alias });
        }
    }
}

fn bind_pattern_identifier(state: &mut ScriptState, pattern: Place<'_>, value: Option<ScriptBinding>, source_expr: Option<Place<'_>>, aliases: &mut Vec<ScriptAlias>) {
    let name = pattern.text().to_owned();
    bind_string(state, name.clone(), source_expr.and_then(|expr| state.eval_string(expr)));
    let is_type_cast = source_expr.is_some_and(|expr| matches!(expr.kind(), "as_expression" | "satisfies_expression" | "type_assertion"));
    let binding = value.unwrap_or(ScriptBinding::Dynamic);
    if let ScriptBinding::Resolved(target) = &binding {
        aliases.push(ScriptAlias { offset: pattern.start(), target: target.clone(), local_name: name.clone(), is_type_cast });
    }
    bind(state, name, binding);
}

fn queue_object_pattern<'tree>(state: &ScriptState, pattern: Place<'tree>, value: Option<&ScriptBinding>, pending: &mut Vec<(Place<'tree>, Option<ScriptBinding>, Option<Place<'tree>>)>) {
    for entry in pattern.children().filter(|child| child.is_named()).take(MAX_WORK) {
        let pair = match entry.kind() {
            "shorthand_property_identifier_pattern" => Some((entry.text().to_owned(), entry)),
            "pair_pattern" => state.property_key(entry.field("key")).zip(entry.field("value")),
            "object_assignment_pattern" => entry.field("left").map(|left| (left.text().to_owned(), left)),
            _ => None,
        };
        if let Some((key, target_pattern)) = pair {
            let member = value.and_then(|base| apply_step(base.clone(), ResolveStep::Member(key)));
            pending.push((target_pattern, member, None));
        }
    }
}

fn queue_array_pattern<'tree>(state: &ScriptState, pattern: Place<'tree>, source_expr: Option<Place<'tree>>, pending: &mut Vec<(Place<'tree>, Option<ScriptBinding>, Option<Place<'tree>>)>) {
    let elements: Vec<Place> = source_expr.map(unwrap_transparent).filter(|expr| expr.kind() == "array").map(named_arguments).unwrap_or_default();
    for (index, entry) in pattern.children().filter(|child| child.is_named()).take(MAX_WORK).enumerate() {
        let element = elements.get(index).copied();
        pending.push((entry, element.and_then(|expr| state.resolve_binding(expr)), element));
    }
}

fn bind_pattern(state: &mut ScriptState, root_pattern: Place<'_>, root_value: Option<ScriptBinding>, root_expr: Option<Place<'_>>, aliases: &mut Vec<ScriptAlias>) {
    let mut pending = vec![(root_pattern, root_value, root_expr)];
    for _ in 0..MAX_WORK {
        let Some((pattern, value, source_expr)) = pending.pop() else {
            break;
        };
        match pattern.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => bind_pattern_identifier(state, pattern, value, source_expr, aliases),
            "object_pattern" => queue_object_pattern(state, pattern, value.as_ref(), &mut pending),
            "array_pattern" => queue_array_pattern(state, pattern, source_expr, &mut pending),
            "assignment_pattern" => pending.extend(pattern.field("left").map(|left| (left, value, source_expr))),
            "rest_pattern" => pending.extend(pattern.children().find(|child| child.is_named()).map(|inner| (inner, Some(ScriptBinding::Dynamic), None))),
            _ => {}
        }
    }
}

fn resolve_rhs(state: &ScriptState, pattern: Place<'_>, expr: Place<'_>) -> Option<ScriptBinding> {
    let inner = unwrap_transparent(expr);
    if inner.kind() == "object" {
        let properties = state.object_properties(inner);
        if properties.is_empty()
            && let Some(spread) = state.object_spread_binding(inner)
        {
            return Some(spread);
        }
        return Some(ScriptBinding::Properties(Rc::new(properties)));
    }
    if FUNCTION_KINDS.contains(&inner.kind()) && pattern.kind() == "identifier" {
        return Some(ScriptBinding::Resolved(Target::LocalFunction { id: inner.id(), name: pattern.text().to_owned() }));
    }
    state.resolve_binding(expr)
}

fn bind_declarator(state: &mut ScriptState, declarator: Place<'_>, aliases: &mut Vec<ScriptAlias>) {
    let Some(pattern) = declarator.field("name") else {
        return;
    };
    let value_expr = declarator.field("value");
    let resolved = value_expr.and_then(|expr| resolve_rhs(state, pattern, expr));
    bind_pattern(state, pattern, resolved, value_expr, aliases);
}

fn bind_assignment(state: &mut ScriptState, assignment: Place<'_>, aliases: &mut Vec<ScriptAlias>) {
    let (Some(left), Some(right)) = (assignment.field("left"), assignment.field("right")) else {
        return;
    };
    if left.kind() == "identifier" {
        let resolved = resolve_rhs(state, left, right);
        bind_pattern(state, left, resolved, Some(right), aliases);
    }
}

fn this_owner_of(place: Place<'_>) -> Option<Option<usize>> {
    match place.kind() {
        "method_definition" | "public_field_definition" | "field_definition" | "class_static_block" => {
            let parent = place.parent()?;
            if parent.kind() == "class_body" {
                return Some(parent.parent().map(Place::id));
            }
            if parent.kind() == "object" {
                return Some(Some(parent.id()));
            }
            Some(None)
        }
        "function_expression" | "generator_function" => {
            let object = place.parent().filter(|parent| parent.kind() == "pair").and_then(Place::parent).filter(|owner| owner.kind() == "object");
            Some(object.map(Place::id))
        }
        "function_declaration" | "generator_function_declaration" => Some(None),
        _ => None,
    }
}

fn bind_dynamic_field(state: &mut ScriptState, node: Option<Place<'_>>, aliases: &mut Vec<ScriptAlias>) {
    if let Some(pattern) = node {
        bind_pattern(state, pattern, Some(ScriptBinding::Dynamic), None, aliases);
    }
}

fn hoist_functions_in(state: &mut ScriptState, container: Place<'_>) {
    for child in container.children().filter(|node| node.is_named()) {
        let declared = if child.kind() == "export_statement" { child.field("declaration") } else { Some(child) };
        let Some(function) = declared.filter(|node| matches!(node.kind(), "function_declaration" | "generator_function_declaration")) else {
            continue;
        };
        if let Some(name) = function.field("name") {
            bind(state, name.text().to_owned(), ScriptBinding::Resolved(Target::LocalFunction { id: function.id(), name: name.text().to_owned() }));
        }
    }
}

fn enter_scope(state: &mut ScriptState, place: Place<'_>) {
    if matches!(place.kind(), "function_declaration" | "generator_function_declaration")
        && let Some(name) = place.field("name")
    {
        bind(state, name.text().to_owned(), ScriptBinding::Resolved(Target::LocalFunction { id: place.id(), name: name.text().to_owned() }));
    }
    if SCOPE_KINDS.contains(&place.kind()) {
        state.scopes.push(OpenScope { end: place.range().end, names: Vec::new(), string_names: Vec::new() });
        if matches!(place.kind(), "program" | "statement_block") {
            hoist_functions_in(state, place);
        }
    }
    if let Some(owner) = this_owner_of(place) {
        state.owners.push((owner, place.range().end));
    }
}

fn open_function(state: &mut ScriptState, place: Place<'_>) {
    if matches!(place.kind(), "function_expression" | "generator_function")
        && let Some(name) = place.field("name")
    {
        bind(state, name.text().to_owned(), ScriptBinding::Resolved(Target::LocalFunction { id: place.id(), name: name.text().to_owned() }));
    }
    for (param, type_name, is_typeof) in parameter_specs_of(place) {
        let binding = match type_name.as_deref() {
            Some(known) if is_typeof => state.resolve_typeof_binding(known),
            Some(known) => state.classes_by_name.get(known).map_or(ScriptBinding::Dynamic, |class_id| ScriptBinding::ClassInstance(*class_id)),
            None => ScriptBinding::Dynamic,
        };
        bind_string(state, param.clone(), None);
        bind(state, param, binding);
    }
}

impl<'tree> ScriptTargets<'tree> {
    pub fn of(tree: &'tree SyntaxTree<'tree>) -> Self {
        let (classes_by_name, callable_params) = collect_structure(tree);
        let mut state = ScriptState { classes_by_name, callable_params, ..ScriptState::default() };
        let mut calls = Vec::new();
        let mut exports = Vec::new();
        let mut aliases = Vec::new();
        let mut seen_calls: HashSet<(usize, usize)> = HashSet::new();
        for place in tree.places() {
            close_before(&mut state, place.start());
            enter_scope(&mut state, place);
            if place.is_named() && FUNCTION_KINDS.contains(&place.kind()) {
                open_function(&mut state, place);
            }
            match place.kind() {
                "for_in_statement" if place.field("kind").is_some() => bind_dynamic_field(&mut state, place.field("left"), &mut aliases),
                "catch_clause" => bind_dynamic_field(&mut state, place.field("parameter"), &mut aliases),
                "import_statement" => bind_import(&mut state, place, &mut aliases),
                "export_statement" => record_export(&state, place, &mut exports),
                "variable_declarator" => bind_declarator(&mut state, place, &mut aliases),
                "assignment_expression" => bind_assignment(&mut state, place, &mut aliases),
                "call_expression" => {
                    let direct = state.resolve_direct_call(place);
                    state.resolve_callbacks(place, direct.as_ref().map(|resolved| &resolved.target), &mut calls);
                    calls.extend(direct.filter(|resolved| seen_calls.insert((resolved.call_start, place.id()))));
                }
                _ => {}
            }
        }
        Self { calls, exports, aliases }
    }
}
