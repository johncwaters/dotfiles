pub use super::python_resolve::unquote_python;
use super::python_resolve::{MAX_TOTAL_STRINGS_BYTES, OpenScope, PythonBinding, PythonState, collect_structure, dict_literal_keys, parameter_names_of, unwrap_python};
use super::{ResolvedCall, Target};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

pub struct PythonTargets<'tree> {
    pub calls: Vec<ResolvedCall<'tree>>,
    pub static_import_calls: HashSet<usize>,
    dict_keys_by_call: HashMap<usize, HashMap<String, HashSet<String>>>,
    async_ranges: Vec<Range<usize>>,
}

impl PythonTargets<'_> {
    pub fn is_in_async(&self, offset: usize) -> bool {
        self.async_ranges.iter().any(|range| range.contains(&offset))
    }

    pub fn dict_keys_for(&self, call_id: usize) -> Option<&HashMap<String, HashSet<String>>> {
        self.dict_keys_by_call.get(&call_id)
    }
}

fn pop_scope_entries(state: &mut PythonState, ended: OpenScope) {
    ended.names.into_iter().for_each(|name| {
        state.bindings.get_mut(&name).and_then(Vec::pop);
    });
    ended.string_names.into_iter().for_each(|name| {
        state.strings.get_mut(&name).and_then(Vec::pop);
    });
    ended.dict_key_names.into_iter().for_each(|name| {
        state.dict_keys.get_mut(&name).and_then(Vec::pop);
    });
    ended.static_import_names.into_iter().for_each(|name| {
        state.static_imports.get_mut(&name).and_then(Vec::pop);
    });
}

fn close_before(state: &mut PythonState, offset: usize) {
    while let Some(ended) = state.scopes.pop_if(|scope| scope.end <= offset) {
        pop_scope_entries(state, ended);
    }
    while state.classes.pop_if(|(_, end)| *end <= offset).is_some() {}
}

fn bind(state: &mut PythonState, name: String, binding: PythonBinding) {
    state.bindings.entry(name.clone()).or_default().push(binding);
    if let Some(scope) = state.scopes.last_mut() {
        scope.names.push(name);
    }
}

fn bind_string(state: &mut PythonState, name: String, text: Option<String>) {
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

fn bind_dict_keys(state: &mut PythonState, name: String, keys: Option<HashSet<String>>) {
    state.dict_keys.entry(name.clone()).or_default().push(keys);
    if let Some(scope) = state.scopes.last_mut() {
        scope.dict_key_names.push(name);
    }
}

fn bind_static_import(state: &mut PythonState, name: String, is_static: bool) {
    state.static_imports.entry(name.clone()).or_default().push(is_static);
    if let Some(scope) = state.scopes.last_mut() {
        scope.static_import_names.push(name);
    }
}

fn bind_non_import_name(state: &mut PythonState, name: String, binding: PythonBinding, text: Option<String>, keys: Option<HashSet<String>>) {
    bind_string(state, name.clone(), text);
    bind_dict_keys(state, name.clone(), keys);
    bind_static_import(state, name.clone(), false);
    bind(state, name, binding);
}

fn bind_dynamic_names(state: &mut PythonState, root: Option<Place<'_>>) {
    for node in root.into_iter().flat_map(Place::within).filter(|node| node.kind() == "identifier") {
        bind_non_import_name(state, node.text().to_owned(), PythonBinding::Dynamic, None, None);
    }
}

fn bind_import_child(state: &mut PythonState, child: Place<'_>) {
    if child.kind() == "dotted_name" {
        let root = child.text().split('.').next().unwrap_or(child.text()).to_owned();
        bind_static_import(state, root.clone(), true);
        bind(state, root.clone(), PythonBinding::Resolved(Target::Imported { module: root, path: Vec::new() }));
        return;
    }
    if let Some((name, alias)) = (child.kind() == "aliased_import").then(|| child.field("name").zip(child.field("alias"))).flatten() {
        let target = Target::Imported { module: name.text().to_owned(), path: Vec::new() };
        bind_static_import(state, alias.text().to_owned(), true);
        bind(state, alias.text().to_owned(), PythonBinding::Resolved(target));
    }
}

fn bind_from_child(state: &mut PythonState, module: &str, child: Place<'_>) {
    if child.kind() == "dotted_name" {
        let imported = child.text().to_owned();
        let target = Target::Imported { module: module.to_owned(), path: vec![imported.clone()] };
        bind_static_import(state, imported.clone(), true);
        bind(state, imported, PythonBinding::Resolved(target));
        return;
    }
    if let Some((name, alias)) = (child.kind() == "aliased_import").then(|| child.field("name").zip(child.field("alias"))).flatten() {
        let target = Target::Imported { module: module.to_owned(), path: vec![name.text().to_owned()] };
        bind_static_import(state, alias.text().to_owned(), true);
        bind(state, alias.text().to_owned(), PythonBinding::Resolved(target));
    }
}

fn rhs_binding(state: &PythonState, right: Place<'_>) -> PythonBinding {
    let inner = unwrap_python(right);
    if inner.kind() == "dictionary" {
        return PythonBinding::Properties(Rc::new(state.dictionary_properties(inner)));
    }
    state.resolve_binding(right).unwrap_or(PythonBinding::Dynamic)
}

fn bind_assignment(state: &mut PythonState, left: Place<'_>, right: Place<'_>) {
    if left.kind() == "identifier" {
        let text = state.eval_string(right);
        let keys = dict_literal_keys(right);
        let binding = rhs_binding(state, right);
        bind_non_import_name(state, left.text().to_owned(), binding, text, keys);
        return;
    }
    if left.kind() == "attribute"
        && left.field("object").is_some_and(|owner| owner.text() == "self")
        && let Some((class_id, _)) = state.classes.last().copied()
        && let Some(attr) = left.field("attribute")
    {
        let binding = rhs_binding(state, right);
        state.self_attrs.insert((class_id, attr.text().to_owned()), binding);
        return;
    }
    if !matches!(left.kind(), "pattern_list" | "tuple_pattern" | "list_pattern") {
        return;
    }
    let unwrapped = unwrap_python(right);
    let values: Vec<Place> = matches!(unwrapped.kind(), "expression_list" | "tuple" | "list").then(|| unwrapped.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
    for (index, target_place) in left.children().filter(|child| child.kind() == "identifier").enumerate() {
        let binding = values.get(index).and_then(|expr| state.resolve_binding(*expr)).unwrap_or(PythonBinding::Dynamic);
        bind_non_import_name(state, target_place.text().to_owned(), binding, None, None);
    }
}

fn callee_uses_static_import(state: &PythonState, callee: Place<'_>) -> bool {
    let root_name = match callee.kind() {
        "identifier" => Some(callee.text()),
        "attribute" => callee.field("object").filter(|owner| owner.kind() == "identifier").map(Place::text),
        _ => None,
    };
    root_name.is_some_and(|name| state.static_imports.get(name).and_then(|stack| stack.last()).copied() == Some(true))
}

fn capture_call_dict_keys(state: &PythonState, place: Place<'_>, dict_keys_by_call: &mut HashMap<usize, HashMap<String, HashSet<String>>>) {
    let Some(arguments) = place.field("arguments") else {
        return;
    };
    let mut active = HashMap::new();
    for splat in arguments.children().filter(|child| child.kind() == "dictionary_splat") {
        for identifier in splat.within().filter(|node| node.kind() == "identifier") {
            if let Some(Some(keys)) = state.dict_keys.get(identifier.text()).and_then(|stack| stack.last()) {
                active.insert(identifier.text().to_owned(), keys.clone());
            }
        }
    }
    if !active.is_empty() {
        dict_keys_by_call.insert(place.id(), active);
    }
}

fn record_call<'tree>(
    state: &PythonState,
    place: Place<'tree>,
    calls: &mut Vec<ResolvedCall<'tree>>,
    static_import_calls: &mut HashSet<usize>,
    dict_keys_by_call: &mut HashMap<usize, HashMap<String, HashSet<String>>>,
) {
    capture_call_dict_keys(state, place, dict_keys_by_call);
    if let Some(callee) = place.field("function")
        && callee_uses_static_import(state, callee)
    {
        static_import_calls.insert(place.id());
    }
    let direct = place.field("function").and_then(|callee| state.resolve_target_and_keywords(callee)).map(|(target, preset_keywords)| ResolvedCall {
        call_start: place.start(),
        call: place,
        target,
        arguments: place.field("arguments"),
        is_callback: false,
        skips_first_argument: false,
        preset_keywords,
    });
    state.resolve_callbacks(place, direct.as_ref().map(|resolved| &resolved.target), calls);
    calls.extend(direct);
}

fn is_method_definition(place: Place<'_>) -> bool {
    let parent = place.parent();
    let owner = parent.filter(|node| node.kind() == "decorated_definition").and_then(Place::parent).or(parent);
    owner.filter(|node| node.kind() == "block").and_then(Place::parent).is_some_and(|node| node.kind() == "class_definition")
}

fn hoist_functions_in(state: &mut PythonState, container: Place<'_>) {
    if container.parent().is_some_and(|parent| parent.kind() == "class_definition") {
        return;
    }
    for child in container.children().filter(|node| node.is_named()) {
        let declared = if child.kind() == "decorated_definition" { child.field("definition") } else { Some(child) };
        let Some(function) = declared.filter(|node| node.kind() == "function_definition") else {
            continue;
        };
        if let Some(name) = function.field("name") {
            let binding = PythonBinding::Resolved(Target::LocalFunction { id: function.id(), name: name.text().to_owned() });
            bind_non_import_name(state, name.text().to_owned(), binding, None, None);
        }
    }
}

fn enter_scope(state: &mut PythonState, place: Place<'_>) {
    if place.kind() == "function_definition"
        && !is_method_definition(place)
        && let Some(name) = place.field("name")
    {
        let binding = PythonBinding::Resolved(Target::LocalFunction { id: place.id(), name: name.text().to_owned() });
        bind_non_import_name(state, name.text().to_owned(), binding, None, None);
    }
    if matches!(place.kind(), "module" | "function_definition" | "lambda") {
        state.scopes.push(OpenScope { end: place.range().end, names: Vec::new(), string_names: Vec::new(), dict_key_names: Vec::new(), static_import_names: Vec::new() });
        if place.kind() == "module" {
            hoist_functions_in(state, place);
        }
    }
    if place.kind() == "block" {
        hoist_functions_in(state, place);
    }
    if place.kind() == "class_definition" {
        state.classes.push((place.id(), place.range().end));
    }
}

fn visit_place<'tree>(
    state: &mut PythonState,
    place: Place<'tree>,
    calls: &mut Vec<ResolvedCall<'tree>>,
    static_import_calls: &mut HashSet<usize>,
    dict_keys_by_call: &mut HashMap<usize, HashMap<String, HashSet<String>>>,
) {
    if place.kind() == "function_definition" {
        parameter_names_of(place).into_iter().for_each(|param| bind_non_import_name(state, param, PythonBinding::Dynamic, None, None));
        return;
    }
    match place.kind() {
        "for_statement" | "for_in_clause" => bind_dynamic_names(state, place.field("left")),
        "as_pattern_target" => bind_dynamic_names(state, Some(place)),
        "import_statement" => place.children().filter(|child| child.is_named()).for_each(|child| bind_import_child(state, child)),
        "import_from_statement" => {
            if let Some(module) = place.field("module_name").map(Place::text) {
                place.children().filter(|child| child.is_named() && !child.is_field("module_name")).for_each(|child| bind_from_child(state, module, child));
            }
        }
        "assignment" => place.field("left").zip(place.field("right")).into_iter().for_each(|(left, right)| bind_assignment(state, left, right)),
        "named_expression" => place.field("name").zip(place.field("value")).into_iter().for_each(|(left, right)| bind_assignment(state, left, right)),
        "call" => record_call(state, place, calls, static_import_calls, dict_keys_by_call),
        _ => {}
    }
}

impl<'tree> PythonTargets<'tree> {
    pub fn of(tree: &'tree SyntaxTree<'tree>) -> Self {
        let structure = collect_structure(tree);
        let mut state = PythonState { classes_by_name: structure.classes_by_name, callable_params: structure.callable_params, ..PythonState::default() };
        let mut calls = Vec::new();
        let mut static_import_calls = HashSet::new();
        let mut dict_keys_by_call = HashMap::new();
        for place in tree.places() {
            close_before(&mut state, place.start());
            enter_scope(&mut state, place);
            visit_place(&mut state, place, &mut calls, &mut static_import_calls, &mut dict_keys_by_call);
        }
        Self { calls, static_import_calls, dict_keys_by_call, async_ranges: structure.async_ranges }
    }
}
