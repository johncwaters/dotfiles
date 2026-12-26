use super::{ResolvedCall, Target};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

const MAX_STEPS: usize = 24;
const MAX_WORK: usize = 64;
const CALLBACK_METHODS: [&str; 14] =
    ["for_each", "map", "and_then", "or_else", "filter_map", "flat_map", "inspect", "try_for_each", "unwrap_or_else", "map_err", "map_or_else", "then", "filter", "retain"];

#[derive(Clone)]
pub struct RustUse {
    pub offset: usize,
    pub local_name: String,
    pub full_path: Vec<String>,
    pub is_renamed: bool,
}

pub struct RustTargets<'tree> {
    pub calls: Vec<ResolvedCall<'tree>>,
    pub uses: Vec<RustUse>,
    pub wildcard_prefixes: Vec<Vec<String>>,
}

#[derive(Clone)]
enum RustBinding {
    Resolved(Target),
    Fields(HashMap<String, Target>),
    LocalOwner,
    Dynamic,
}

struct OpenScope {
    end: usize,
    names: Vec<String>,
}

#[derive(Default)]
struct RustState {
    scopes: Vec<OpenScope>,
    bindings: HashMap<String, Vec<RustBinding>>,
    impls: Vec<(usize, usize)>,
    callable_params: HashMap<usize, Vec<usize>>,
}

fn unwrap_rust(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..MAX_STEPS {
        let next = match current.kind() {
            "parenthesized_expression" => current.children().find(|child| child.is_named()),
            "generic_function" => current.field("function"),
            "type_cast_expression" => current.field("value"),
            _ => None,
        };
        let Some(inner) = next else {
            break;
        };
        current = inner;
    }
    current
}

fn parameter_names_of<'tree>(function: Place<'tree>) -> Vec<String> {
    let Some(params) = function.field("parameters") else {
        return Vec::new();
    };
    let pattern_of = |child: Place<'tree>| child.field("pattern").map(|pattern| pattern.children().find(|part| part.kind() == "identifier").unwrap_or(pattern));
    params.children().filter(|child| child.kind() == "parameter").filter_map(pattern_of).filter(|name| name.kind() == "identifier").map(|name| name.text().to_owned()).collect()
}

fn record_called_param(call: Place<'_>, open_functions: &[(usize, usize, Vec<String>)], callable_params: &mut HashMap<usize, Vec<usize>>) {
    let Some(callee) = call.field("function").map(unwrap_rust).filter(|node| node.kind() == "identifier") else {
        return;
    };
    let called_name = callee.text();
    let Some((function_id, _, params)) = open_functions.iter().rev().find(|(_, _, names)| names.iter().any(|name| name == called_name)) else {
        return;
    };
    let Some(position) = params.iter().position(|name| name == called_name) else {
        return;
    };
    let slots = callable_params.entry(*function_id).or_default();
    if !slots.contains(&position) {
        slots.push(position);
    }
}

fn collect_callable_params(tree: &SyntaxTree) -> HashMap<usize, Vec<usize>> {
    let mut callable_params: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut open_functions: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for place in tree.places() {
        while open_functions.pop_if(|(_, end, _)| *end <= place.start()).is_some() {}
        if place.kind() == "function_item" {
            open_functions.push((place.id(), place.range().end, parameter_names_of(place)));
        }
        if place.kind() == "call_expression" {
            record_called_param(place, &open_functions, &mut callable_params);
        }
    }
    callable_params
}

fn find_matching_angle(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'-' && bytes.get(index + 1) == Some(&b'>') {
            index += 2;
            continue;
        }
        if bytes[index] == b'<' {
            depth += 1;
        }
        if bytes[index] == b'>' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn split_plain_rust_path(text: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut angle_depth = 0_usize;
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'-' if bytes.get(index + 1) == Some(&b'>') => {
                if angle_depth == 0 {
                    current.push_str("->");
                }
                index += 2;
                continue;
            }
            b'<' => angle_depth += 1,
            b'>' if angle_depth > 0 => angle_depth -= 1,
            b':' if angle_depth == 0 && bytes.get(index + 1) == Some(&b':') => {
                if !current.trim().is_empty() {
                    segments.push(current.trim().to_owned());
                }
                current.clear();
                index += 2;
                continue;
            }
            byte if angle_depth == 0 => current.push(char::from(byte)),
            _ => {}
        }
        index += 1;
    }
    if !current.trim().is_empty() {
        segments.push(current.trim().to_owned());
    }
    segments
}

fn split_rust_path(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.starts_with('<')
        && let Some(close) = find_matching_angle(trimmed)
    {
        let inner = trimmed[1..close].trim();
        let target_type = inner.split_once(" as ").map_or(inner, |(_, trait_side)| trait_side.trim());
        let mut segments = split_plain_rust_path(target_type);
        segments.extend(split_plain_rust_path(&trimmed[close + 1..]));
        return segments;
    }
    split_plain_rust_path(trimmed)
}

fn push_use_leaf(prefix: Vec<String>, node: Place<'_>, entries: &mut Vec<RustUse>) {
    let mut full = prefix;
    if node.kind() == "scoped_identifier" {
        full.extend(split_rust_path(node.text()));
    }
    if matches!(node.kind(), "identifier" | "crate" | "super") {
        full.push(node.text().to_owned());
    }
    if let Some(local_name) = full.last().cloned() {
        entries.push(RustUse { offset: node.start(), local_name, full_path: full, is_renamed: false });
    }
}

fn push_use_as(prefix: Vec<String>, node: Place<'_>, entries: &mut Vec<RustUse>) {
    let (Some(path), Some(alias)) = (node.field("path"), node.field("alias")) else {
        return;
    };
    let mut full = prefix;
    full.extend(split_rust_path(path.text()).into_iter().filter(|segment| segment != "self"));
    entries.push(RustUse { offset: path.start(), local_name: alias.text().to_owned(), full_path: full, is_renamed: true });
}

fn queue_use_list<'tree>(mut prefix: Vec<String>, node: Place<'tree>, pending: &mut Vec<(Vec<String>, Place<'tree>)>) {
    if let Some(path) = node.field("path") {
        prefix.extend(split_rust_path(path.text()));
    }
    let list = node.field("list").unwrap_or(node);
    pending.extend(list.children().filter(|child| child.is_named()).map(|child| (prefix.clone(), child)));
}

fn expand_use_declaration(declaration: Place<'_>, wildcards: &mut Vec<Vec<String>>) -> Vec<RustUse> {
    let Some(argument) = declaration.field("argument") else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut pending = vec![(Vec::new(), argument)];
    for _ in 0..MAX_WORK {
        let Some((prefix, node)) = pending.pop() else {
            break;
        };
        match node.kind() {
            "identifier" | "crate" | "self" | "super" | "scoped_identifier" => push_use_leaf(prefix, node, &mut entries),
            "use_as_clause" => push_use_as(prefix, node, &mut entries),
            "scoped_use_list" | "use_list" => queue_use_list(prefix, node, &mut pending),
            "use_wildcard" => {
                let mut full = prefix;
                if let Some(path) = node.children().find(|child| child.is_named()) {
                    full.extend(split_rust_path(path.text()).into_iter().filter(|segment| segment != "self"));
                }
                if !full.is_empty() {
                    wildcards.push(full);
                }
            }
            _ => {}
        }
    }
    entries
}

fn target_from_path(segments: Vec<String>) -> Target {
    if segments.len() >= 2 {
        return Target::Imported { module: segments[..segments.len() - 1].join("::"), path: vec![segments[segments.len() - 1].clone()] };
    }
    Target::Global(segments)
}

impl RustState {
    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.scopes.pop_if(|scope| scope.end <= offset) {
            ended.names.into_iter().for_each(|name| {
                self.bindings.get_mut(&name).and_then(Vec::pop);
            });
        }
        while self.impls.pop_if(|(_, end)| *end <= offset).is_some() {}
    }

    fn bind(&mut self, name: String, binding: RustBinding) {
        self.bindings.entry(name.clone()).or_default().push(binding);
        if let Some(scope) = self.scopes.last_mut() {
            scope.names.push(name);
        }
    }

    fn lookup(&self, name: &str) -> Option<&RustBinding> {
        self.bindings.get(name)?.last()
    }

    fn resolve_path_segments(&self, segments: &[String]) -> Option<Target> {
        let first = segments.first()?;
        if first == "Self" && segments.len() == 2 {
            let owner_id = self.impls.last().map_or(0, |(id, _)| *id);
            return Some(Target::OwnMethod { owner_id, name: segments[1].clone() });
        }
        if first == "self" && segments.len() >= 2 {
            if let Some(RustBinding::Resolved(bound)) = self.lookup(&segments[1]) {
                let mut combined: Vec<String> = bound.full_segments().into_iter().map(str::to_owned).collect();
                combined.extend(segments.iter().skip(2).cloned());
                return Some(target_from_path(combined));
            }
            if segments.len() == 2 {
                return Some(Target::OwnMethod { owner_id: 0, name: segments[1].clone() });
            }
        }
        if segments.len() == 2 && matches!(self.lookup(first), Some(RustBinding::LocalOwner)) {
            return Some(Target::OwnMethod { owner_id: 0, name: segments[1].clone() });
        }
        if let Some(RustBinding::Resolved(base)) = self.lookup(first) {
            let mut combined: Vec<String> = base.full_segments().into_iter().map(str::to_owned).collect();
            combined.extend(segments.iter().skip(1).cloned());
            return Some(target_from_path(combined));
        }
        (!matches!(self.lookup(first), Some(RustBinding::Dynamic))).then(|| target_from_path(segments.to_vec()))
    }

    fn resolve_field(&self, node: Place<'_>) -> Option<Target> {
        let receiver = unwrap_rust(node.field("value")?);
        let field_name = node.field("field")?.text();
        if receiver.kind() == "self" {
            let owner_id = self.impls.last().map_or(0, |(id, _)| *id);
            return Some(Target::OwnMethod { owner_id, name: field_name.to_owned() });
        }
        if let Some(RustBinding::Fields(fields)) = (receiver.kind() == "identifier").then(|| self.lookup(receiver.text())).flatten() {
            return fields.get(field_name).cloned();
        }
        None
    }

    fn resolve_expression(&self, expression: Place<'_>) -> Option<Target> {
        let node = unwrap_rust(expression);
        match node.kind() {
            "identifier" => match self.lookup(node.text()) {
                Some(RustBinding::Resolved(target)) => Some(target.clone()),
                Some(_) => None,
                None => Some(Target::Global(vec![node.text().to_owned()])),
            },
            "scoped_identifier" => self.resolve_path_segments(&split_rust_path(node.text())),
            "field_expression" => self.resolve_field(node),
            _ => None,
        }
    }

    fn struct_fields(&self, expression: Place<'_>) -> Option<HashMap<String, Target>> {
        let body = expression.field("body")?;
        let mut fields = HashMap::new();
        for initializer in body.children().filter(|child| child.kind() == "field_initializer") {
            let entry = initializer.field("field").zip(initializer.field("value").and_then(|expr| self.resolve_expression(expr)));
            if let Some((name, target)) = entry {
                fields.insert(name.text().to_owned(), target);
            }
        }
        (!fields.is_empty()).then_some(fields)
    }

    fn bind_let(&mut self, declaration: Place<'_>) {
        let Some(pattern) = declaration.field("pattern") else {
            return;
        };
        let value = declaration.field("value").map(unwrap_rust);
        if pattern.kind() == "identifier" {
            let binding = value
                .and_then(|expr| if expr.kind() == "struct_expression" { self.struct_fields(expr).map(RustBinding::Fields) } else { self.resolve_expression(expr).map(RustBinding::Resolved) })
                .unwrap_or(RustBinding::Dynamic);
            self.bind(pattern.text().to_owned(), binding);
            return;
        }
        if pattern.kind() == "tuple_pattern" {
            let elements: Vec<Place> = value.filter(|expr| expr.kind() == "tuple_expression").map(|tuple| tuple.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
            for (index, entry) in pattern.children().filter(|child| child.kind() == "identifier").enumerate() {
                let binding = elements.get(index).and_then(|expr| self.resolve_expression(*expr)).map(RustBinding::Resolved).unwrap_or(RustBinding::Dynamic);
                self.bind(entry.text().to_owned(), binding);
            }
        }
    }

    fn resolve_callbacks<'tree>(&self, call: Place<'tree>, direct_target: Option<&Target>, calls: &mut Vec<ResolvedCall<'tree>>) {
        let (Some(arguments), Some(callee)) = (call.field("arguments"), call.field("function").map(unwrap_rust)) else {
            return;
        };
        let passed: Vec<Place> = arguments.children().filter(|child| child.is_named()).collect();
        for slot in self.callback_slots(callee, direct_target) {
            if let Some(target) = passed.get(slot).and_then(|expr| self.resolve_expression(*expr)) {
                calls.push(ResolvedCall { call_start: passed[slot].start(), call, target, arguments: None, is_callback: true, skips_first_argument: false, preset_keywords: Vec::new() });
            }
        }
    }

    fn callback_slots(&self, callee: Place<'_>, direct_target: Option<&Target>) -> Vec<usize> {
        if let Some(Target::LocalFunction { id, .. }) = direct_target
            && let Some(slots) = self.callable_params.get(id)
        {
            return slots.clone();
        }
        if callee.kind() == "field_expression" && callee.field("field").is_some_and(|field| CALLBACK_METHODS.contains(&field.text())) {
            return vec![0];
        }
        if matches!(callee.kind(), "identifier" | "scoped_identifier") && callee.text().ends_with("spawn") {
            return vec![0];
        }
        Vec::new()
    }

    fn record_use(&mut self, declaration: Place<'_>, uses: &mut Vec<RustUse>, wildcards: &mut Vec<Vec<String>>) {
        for entry in expand_use_declaration(declaration, wildcards) {
            if entry.local_name != "_" {
                self.bind(entry.local_name.clone(), RustBinding::Resolved(target_from_path(entry.full_path.clone())));
            }
            uses.push(entry);
        }
    }

    fn hoist_items_in(&mut self, container: Place<'_>) {
        if container.parent().is_some_and(|parent| matches!(parent.kind(), "impl_item" | "trait_item")) {
            return;
        }
        for child in container.children() {
            if child.kind() == "function_item"
                && let Some(name) = child.field("name")
            {
                self.bind(name.text().to_owned(), RustBinding::Resolved(Target::LocalFunction { id: child.id(), name: name.text().to_owned() }));
                continue;
            }
            if matches!(child.kind(), "struct_item" | "enum_item" | "union_item" | "trait_item" | "type_item" | "mod_item")
                && let Some(name) = child.field("name")
            {
                self.bind(name.text().to_owned(), RustBinding::LocalOwner);
            }
        }
    }

    fn enter_scope(&mut self, place: Place<'_>) {
        let is_free_function = place.kind() == "function_item" && !place.parent().and_then(Place::parent).is_some_and(|owner| matches!(owner.kind(), "impl_item" | "trait_item"));
        if is_free_function && let Some(name) = place.field("name") {
            self.bind(name.text().to_owned(), RustBinding::Resolved(Target::LocalFunction { id: place.id(), name: name.text().to_owned() }));
        }
        if matches!(place.kind(), "source_file" | "mod_item" | "block" | "function_item" | "for_expression" | "closure_expression") {
            self.scopes.push(OpenScope { end: place.range().end, names: Vec::new() });
            if matches!(place.kind(), "source_file" | "block") {
                self.hoist_items_in(place);
            }
        }
        if place.kind() == "declaration_list" {
            self.hoist_items_in(place);
        }
        if place.kind() == "impl_item" {
            self.impls.push((place.id(), place.range().end));
        }
    }

    fn record_call<'tree>(&self, place: Place<'tree>, calls: &mut Vec<ResolvedCall<'tree>>) {
        let direct = place.field("function").and_then(|callee| self.resolve_expression(callee)).map(|target| ResolvedCall {
            call_start: place.start(),
            call: place,
            target,
            arguments: place.field("arguments"),
            is_callback: false,
            skips_first_argument: false,
            preset_keywords: Vec::new(),
        });
        self.resolve_callbacks(place, direct.as_ref().map(|resolved| &resolved.target), calls);
        calls.extend(direct);
    }

    fn bind_dynamic_names(&mut self, root: Option<Place<'_>>) {
        root.into_iter().flat_map(Place::within).filter(|node| node.kind() == "identifier").for_each(|node| self.bind(node.text().to_owned(), RustBinding::Dynamic));
    }

    fn visit<'tree>(&mut self, place: Place<'tree>, calls: &mut Vec<ResolvedCall<'tree>>, uses: &mut Vec<RustUse>, wildcards: &mut Vec<Vec<String>>) {
        if place.kind() == "function_item" {
            parameter_names_of(place).into_iter().for_each(|param| self.bind(param, RustBinding::Dynamic));
            return;
        }
        match place.kind() {
            "function_signature_item" if place.parent().and_then(Place::parent).is_some_and(|owner| owner.kind() == "foreign_mod_item") => {
                if let Some(name) = place.field("name") {
                    self.bind(name.text().to_owned(), RustBinding::Dynamic);
                }
            }
            "for_expression" => self.bind_dynamic_names(place.field("pattern")),
            "closure_expression" => self.bind_dynamic_names(place.field("parameters")),
            "use_declaration" => self.record_use(place, uses, wildcards),
            "let_declaration" => self.bind_let(place),
            "const_item" | "static_item" => {
                if let Some((name, target)) = place.field("name").zip(place.field("value").and_then(|expr| self.resolve_expression(expr))) {
                    self.bind(name.text().to_owned(), RustBinding::Resolved(target));
                }
            }
            "call_expression" => self.record_call(place, calls),
            _ => {}
        }
    }
}

impl<'tree> RustTargets<'tree> {
    pub fn of(tree: &'tree SyntaxTree<'tree>) -> Self {
        let mut state = RustState { callable_params: collect_callable_params(tree), ..RustState::default() };
        let mut calls = Vec::new();
        let mut uses = Vec::new();
        let mut wildcard_prefixes = Vec::new();
        for place in tree.places() {
            state.close_before(place.start());
            state.enter_scope(place);
            state.visit(place, &mut calls, &mut uses, &mut wildcard_prefixes);
        }
        Self { calls, uses, wildcard_prefixes }
    }
}
