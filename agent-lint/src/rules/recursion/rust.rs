use super::cycles::{Call, reports_of_cycles};
use super::reaches::Reaches;
use super::rust_names::{CallSite, CalledPath, DeclaredNames, Owner, without_generics};
use super::rust_shadows::record_shadows;
use super::rust_types::{OwnTypes, RustOwn, RustStep, collect_own_types, match_pattern_bindings, rust_expr_step, rust_own_type, variant_matches_owner};
use crate::call_target::Target;
use crate::call_target::rust::RustTargets;
use crate::pattern::Pattern;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const ITERATING_CALLS: [&str; 34] = [
    "all",
    "and_then",
    "any",
    "filter",
    "filter_map",
    "find",
    "find_map",
    "flat_map",
    "fold",
    "for_each",
    "inspect",
    "is_none_or",
    "is_some_and",
    "map",
    "map_err",
    "map_or",
    "map_or_else",
    "map_while",
    "max_by_key",
    "min_by_key",
    "or_else",
    "partition",
    "position",
    "reduce",
    "retain",
    "rposition",
    "scan",
    "skip_while",
    "sort_by_key",
    "take_while",
    "then",
    "try_fold",
    "try_for_each",
    "unwrap_or_else",
];
const SPAWNING_CALLS: [&str; 3] = ["spawn", "spawn_blocking", "spawn_local"];

static CALLED_ON_SELF: Pattern = Pattern::new(r"^\(\s*&?\s*(?:mut\s+)?self\s*[,)]");

struct OpenFrame<'source> {
    end: usize,
    kind: &'source str,
    names: Vec<&'source str>,
    same_type_vars: Vec<&'source str>,
}

#[derive(Clone, Copy)]
struct VisibleScope {
    module: usize,
    scope: usize,
}

#[derive(Default)]
struct OpenFrames<'source> {
    frames: Vec<OpenFrame<'source>>,
    modules: Vec<usize>,
    owners: Vec<Option<Owner<'source>>>,
    callers: Vec<Option<usize>>,
    scopes_by_name: HashMap<&'source str, Vec<VisibleScope>>,
    same_type_vars: HashMap<&'source str, Vec<RustOwn>>,
}

struct Resolver<'source> {
    declared: DeclaredNames<'source>,
    shadows: Reaches<'source>,
    own_types: OwnTypes<'source>,
}

fn last_name_of(callee: Place<'_>) -> &str {
    let text = callee.text();
    let start = text.rfind(|letter: char| !letter.is_alphanumeric() && letter != '_').map_or(0, |index| index + text[index..].chars().next().map_or(1, char::len_utf8));
    &text[start..]
}

fn is_spawned(place: Place) -> bool {
    let call = place.parent().and_then(Place::parent).filter(|call| call.kind() == "call_expression");
    call.and_then(|known| known.field("function")).is_some_and(|callee| SPAWNING_CALLS.contains(&last_name_of(callee)))
}

fn pattern_identifiers<'source>(pattern: Place<'source>) -> Vec<&'source str> {
    pattern.within().filter(|node| node.kind() == "identifier" && node.parent().is_none_or(|parent| parent.kind() != "scoped_identifier")).map(Place::text).collect()
}

fn own_parameters_of<'source>(function: Place<'source>, owner_name: &'source str) -> Vec<(&'source str, RustOwn)> {
    let Some(params) = function.field("parameters") else {
        return Vec::new();
    };
    let mut bound = Vec::new();
    for param in params.children().filter(|child| child.kind() == "parameter") {
        let own_kind = param.field("type").and_then(|declared| rust_own_type(declared.text(), owner_name));
        if let (Some(kind), Some(pattern)) = (own_kind, param.field("pattern")) {
            bound.extend(pattern_identifiers(pattern).into_iter().map(|name| (name, kind)));
        }
    }
    bound
}

impl<'source> OpenFrames<'source> {
    fn module(&self) -> usize {
        self.modules.last().copied().unwrap_or_default()
    }

    fn current_owner_name(&self) -> Option<&'source str> {
        self.owners.last().copied().flatten().map(|owner| owner.name())
    }

    fn mark_same_type(&mut self, name: &'source str, kind: RustOwn) {
        self.same_type_vars.entry(name).or_default().push(kind);
        if let Some(frame) = self.frames.last_mut() {
            frame.same_type_vars.push(name);
        }
    }

    fn mark_pattern_same_type(&mut self, pattern: Option<Place<'source>>, kind: RustOwn) {
        if let Some(known) = pattern {
            pattern_identifiers(known).into_iter().for_each(|name| self.mark_same_type(name, kind));
        }
    }

    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            for name in ended.names {
                self.scopes_by_name.get_mut(name).and_then(Vec::pop);
            }
            for name in ended.same_type_vars {
                self.same_type_vars.get_mut(name).and_then(Vec::pop);
            }
            match ended.kind {
                "mod_item" => self.modules.truncate(self.modules.len() - 1),
                "impl_item" | "trait_item" => self.owners.truncate(self.owners.len() - 1),
                "function_item" | "closure_expression" | "async_block" => self.callers.truncate(self.callers.len() - 1),
                _ => {}
            }
        }
    }

    fn open(&mut self, place: Place<'source>, declared: &DeclaredNames<'source>) {
        match place.kind() {
            "source_file" | "block" | "match_arm" | "for_expression" | "if_expression" => {}
            "mod_item" => self.modules.push(place.id()),
            "impl_item" | "trait_item" => self.owners.push(Owner::of(place, self.module())),
            "function_item" => self.callers.push(Some(place.id())),
            "closure_expression" | "async_block" if is_spawned(place) => self.callers.push(None),
            _ => return,
        }
        let visible = VisibleScope { module: self.module(), scope: place.id() };
        let names = declared.names_in_scope(place.id());
        for name in &names {
            self.scopes_by_name.entry(name).or_default().push(visible);
        }
        let own_params = if place.kind() == "function_item" { self.current_owner_name().map(|owner| own_parameters_of(place, owner)).unwrap_or_default() } else { Vec::new() };
        let mut same_type_vars = Vec::with_capacity(own_params.len());
        for (name, kind) in own_params {
            self.same_type_vars.entry(name).or_default().push(kind);
            same_type_vars.push(name);
        }
        self.frames.push(OpenFrame { end: place.range().end, kind: place.kind(), names, same_type_vars });
    }

    fn own_expr_kind(&self, expression: Place<'source>, own_types: &OwnTypes<'source>) -> Option<RustOwn> {
        let owner_name = self.current_owner_name()?;
        let mut current = expression;
        let mut steps = Vec::new();
        for _ in 0..10 {
            let Some((step, next)) = rust_expr_step(current) else {
                break;
            };
            steps.extend(step);
            current = next;
        }
        let mut kind = match current.kind() {
            "self" => RustOwn::Direct,
            "identifier" => self.same_type_vars.get(current.text())?.last().copied()?,
            _ => return None,
        };
        for step in steps.into_iter().rev() {
            kind = match (kind, step) {
                (RustOwn::Direct | RustOwn::Wrapped(_), RustStep::Field(field_name)) => *own_types.fields_by_type.get(owner_name)?.get(field_name)?,
                (RustOwn::Collection { inner_depth }, RustStep::Index) => RustOwn::from_depth(inner_depth),
                (RustOwn::Collection { inner_depth }, RustStep::GetOptional) => RustOwn::Optional { inner_depth },
                (RustOwn::Optional { inner_depth }, RustStep::UnwrapOptional) => RustOwn::from_depth(inner_depth),
                (other, RustStep::UnwrapOptional) => other,
                (RustOwn::Collection { inner_depth } | RustOwn::Optional { inner_depth }, RustStep::Iter) => RustOwn::Collection { inner_depth },
                (other, RustStep::Clone) => other,
                (RustOwn::Optional { inner_depth }, RustStep::AsRefConvert { is_deref }) => RustOwn::Optional { inner_depth: if is_deref { inner_depth.saturating_sub(1) } else { inner_depth } },
                (RustOwn::Wrapped(depth), RustStep::AsRefConvert { .. }) => RustOwn::from_depth(depth.saturating_sub(1)),
                (RustOwn::Collection { inner_depth }, RustStep::AsRefConvert { .. }) => RustOwn::Collection { inner_depth },
                (RustOwn::Direct, RustStep::BorrowConvert) => RustOwn::Direct,
                (RustOwn::Wrapped(depth), RustStep::BorrowConvert) => RustOwn::from_depth(depth.saturating_sub(1)),
                (RustOwn::Optional { inner_depth }, RustStep::BorrowConvert) => RustOwn::Optional { inner_depth },
                (RustOwn::Collection { inner_depth }, RustStep::BorrowConvert) => RustOwn::Collection { inner_depth },
                _ => return None,
            };
        }
        Some(kind)
    }

    fn record_pattern_enum_own(&mut self, pattern: Place<'source>, owner_name: &'source str, own_types: &OwnTypes<'source>) {
        for node in pattern.within().filter(|node| matches!(node.kind(), "tuple_struct_pattern" | "struct_pattern")) {
            let Some(type_node) = node.field("type").filter(|kind| variant_matches_owner(kind.text(), owner_name)) else {
                continue;
            };
            for (bound_pattern, kind) in match_pattern_bindings(node, owner_name, last_name_of(type_node), own_types) {
                self.mark_pattern_same_type(Some(bound_pattern), kind);
            }
        }
    }

    fn record_own_binding(&mut self, place: Place<'source>, own_types: &OwnTypes<'source>) {
        let Some(owner_name) = self.current_owner_name() else {
            return;
        };
        match place.kind() {
            "let_declaration" => {
                let annotated = place.field("type").and_then(|kind| rust_own_type(kind.text(), owner_name));
                let Some(kind) = annotated.or_else(|| place.field("value").and_then(|value| self.own_expr_kind(value, own_types))) else {
                    return;
                };
                let Some(pattern) = place.field("pattern") else {
                    return;
                };
                if kind.is_direct() && matches!(pattern.kind(), "tuple_struct_pattern" | "struct_pattern") {
                    self.record_pattern_enum_own(pattern, owner_name, own_types);
                    return;
                }
                let is_some_or_ok = pattern.kind() == "tuple_struct_pattern" && pattern.field("type").is_some_and(|node| matches!(last_name_of(node), "Some" | "Ok"));
                let bound_kind = if is_some_or_ok { kind.element() } else { kind };
                self.mark_pattern_same_type(Some(pattern), bound_kind);
            }
            "let_condition" => {
                let Some(pattern) = place.field("pattern") else {
                    return;
                };
                match place.field("value").and_then(|value| self.own_expr_kind(value, own_types)) {
                    Some(RustOwn::Direct | RustOwn::Wrapped(_)) => self.record_pattern_enum_own(pattern, owner_name, own_types),
                    Some(optional @ RustOwn::Optional { .. }) => self.mark_pattern_same_type(Some(pattern), optional.element()),
                    Some(collection @ RustOwn::Collection { .. }) => self.mark_pattern_same_type(Some(pattern), collection),
                    None => {}
                }
            }
            "for_expression" => {
                if let Some(iterable @ (RustOwn::Collection { .. } | RustOwn::Optional { .. })) = place.field("value").and_then(|value| self.own_expr_kind(value, own_types)) {
                    self.mark_pattern_same_type(place.field("pattern"), iterable.element());
                }
            }
            "match_arm" => {
                if let Some(pattern) = place.field("pattern") {
                    self.record_pattern_enum_own(pattern, owner_name, own_types);
                }
            }
            "call_expression" => self.record_closure_own(place, own_types),
            _ => {}
        }
    }

    fn record_closure_own(&mut self, call: Place<'source>, own_types: &OwnTypes<'source>) {
        let Some(callee) = call.field("function").filter(|node| node.kind() == "field_expression") else {
            return;
        };
        let Some(iterable @ (RustOwn::Collection { .. } | RustOwn::Optional { .. })) = callee.field("value").and_then(|base| self.own_expr_kind(base, own_types)) else {
            return;
        };
        if !ITERATING_CALLS.contains(&last_name_of(callee)) {
            return;
        }
        let closure = call.field("arguments").and_then(|args| args.children().find(|child| child.kind() == "closure_expression"));
        self.mark_pattern_same_type(closure.and_then(|node| node.field("parameters")), iterable.element());
    }

    fn scope_of(&self, name: &str) -> Option<usize> {
        let nearest = self.scopes_by_name.get(name)?.last()?;
        (nearest.module == self.module()).then_some(nearest.scope)
    }

    fn site(&self) -> Option<CallSite<'source>> {
        let caller = self.callers.last().copied().flatten()?;
        Some(CallSite { caller, module: self.module(), owner: self.owners.last().copied().flatten() })
    }
}

fn path_before<'source>(tokens: &[Place<'source>], name_index: usize) -> Vec<&'source str> {
    let mut segments = Vec::new();
    let mut index = name_index;
    while index >= 2 && tokens[index - 1].text() == "::" {
        segments.push(tokens[index - 2].text());
        index -= 2;
    }
    segments.reverse();
    segments
}

impl<'source> Resolver<'source> {
    fn bare_targets(&self, name: Place<'source>, site: &CallSite<'source>, open_frames: &OpenFrames<'source>) -> Vec<usize> {
        if self.shadows.cover(site.caller, name.text(), name.start()) {
            return Vec::new();
        }
        open_frames.scope_of(name.text()).map_or_else(Vec::new, |scope| self.declared.free_targets(scope, name.text(), site.caller))
    }

    fn scoped_targets(&self, callee: Place<'source>, arguments_text: &str, site: &CallSite<'source>) -> Vec<usize> {
        let (Some(name), Some(path)) = (callee.field("name"), callee.field("path")) else {
            return Vec::new();
        };
        if path.kind() != "bracketed_type" {
            let segments = without_generics(path.text()).split("::").collect();
            return self.declared.path_targets(&CalledPath { segments, function_name: name.text(), is_called_on_self: CALLED_ON_SELF.matches(arguments_text) }, site);
        }
        let qualified = path.children().find(|child| child.kind() == "qualified_type");
        let named: Vec<Place> = qualified.into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        let is_own = named.first().is_some_and(|known| known.text() == "Self");
        named.last().filter(|_| is_own).map_or_else(Vec::new, |known_trait| self.declared.own_targets(name.text(), site, Some(known_trait.text())))
    }

    fn targets(&self, called: Place<'source>, arguments_text: &str, open_frames: &OpenFrames<'source>) -> Vec<usize> {
        let callee = called.field("function").filter(|_| called.kind() == "generic_function").unwrap_or(called);
        let Some(site) = open_frames.site() else {
            return Vec::new();
        };
        match callee.kind() {
            "identifier" => self.bare_targets(callee, &site, open_frames),
            "scoped_identifier" => self.scoped_targets(callee, arguments_text, &site),
            "field_expression" => {
                let is_own = callee.field("value").and_then(|value| open_frames.own_expr_kind(value, &self.own_types)).is_some_and(RustOwn::is_direct);
                callee.field("field").filter(|_| is_own).map_or_else(Vec::new, |field| self.declared.own_targets(field.text(), &site, None))
            }
            _ => Vec::new(),
        }
    }

    fn call_targets(&self, call: Place<'source>, open_frames: &OpenFrames<'source>) -> Vec<usize> {
        let (Some(callee), Some(passed)) = (call.field("function"), call.field("arguments")) else {
            return Vec::new();
        };
        let is_iterating = callee.kind() == "field_expression" && ITERATING_CALLS.contains(&last_name_of(callee));
        let callbacks = passed.children().filter(|child| is_iterating && matches!(child.kind(), "identifier" | "scoped_identifier"));
        let mut targets = self.targets(callee, passed.text(), open_frames);
        targets.extend(callbacks.flat_map(|callback| self.targets(callback, "", open_frames)));
        targets
    }

    fn method_targets(&self, name: &'source str, is_on_self: bool, site: &CallSite<'source>) -> Vec<usize> {
        if !is_on_self {
            return Vec::new();
        }
        self.declared.own_targets(name, site, None)
    }

    fn macro_targets(&self, token_tree: Place<'source>, open_frames: &OpenFrames<'source>) -> Vec<usize> {
        let tokens: Vec<Place> = token_tree.children().collect();
        let Some(site) = open_frames.site() else {
            return Vec::new();
        };
        let called = tokens.windows(2).enumerate().filter(|(_, pair)| pair[0].kind() == "identifier" && pair[1].text().starts_with('('));
        let targets = called.flat_map(|(index, pair)| {
            let text_at = |back: usize| index.checked_sub(back).map_or("", |known| tokens[known].text());
            let name = pair[0];
            if text_at(1) == "." {
                let is_on_self = text_at(2) == "self" && text_at(3) != ".";
                return self.method_targets(name.text(), is_on_self, &site);
            }
            let segments = path_before(&tokens, index);
            if segments.is_empty() {
                return self.bare_targets(name, &site, open_frames);
            }
            self.declared.path_targets(&CalledPath { segments, function_name: name.text(), is_called_on_self: CALLED_ON_SELF.matches(pair[1].text()) }, &site)
        });
        targets.collect()
    }
}

fn shadows_in<'source>(tree: &'source SyntaxTree<'source>) -> Reaches<'source> {
    let mut shadows = Reaches::default();
    let mut open_functions: Vec<(usize, usize)> = Vec::new();
    for place in tree.places() {
        while open_functions.pop_if(|(_, end)| *end <= place.start()).is_some() {}
        if place.kind() == "function_item" {
            open_functions.push((place.id(), place.range().end));
        }
        if let Some((function, _)) = open_functions.last() {
            record_shadows(&mut shadows, place, *function);
        }
    }
    shadows.settle();
    shadows
}

fn append_indirect_rust_calls<'source>(tree: &'source SyntaxTree<'source>, declared: &DeclaredNames<'source>, caller_by_call: &HashMap<usize, usize>, calls: &mut Vec<Call<'source>>) {
    let mut seen: HashSet<(usize, usize)> = calls.iter().map(|entry| (entry.caller, entry.target)).collect();
    for resolved in RustTargets::of(tree).calls {
        let Some(&caller) = caller_by_call.get(&resolved.call.id()) else {
            continue;
        };
        let Target::LocalFunction { id, .. } = resolved.target else {
            continue;
        };
        if let Some((caller_name, target_name)) = seen.insert((caller, id)).then(|| declared.name_of(caller).zip(declared.name_of(id))).flatten() {
            calls.push(Call { caller, caller_name, target: id, target_name });
        }
    }
}

pub fn recursion_in_rust<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let resolver = Resolver { declared: DeclaredNames::of(tree), shadows: shadows_in(tree), own_types: collect_own_types(tree) };
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
    let mut caller_by_call = HashMap::new();
    for place in tree.places() {
        open_frames.close_before(place.start());
        open_frames.open(place, &resolver.declared);
        open_frames.record_own_binding(place, &resolver.own_types);
        let targets = match place.kind() {
            "call_expression" => resolver.call_targets(place, &open_frames),
            "token_tree" => resolver.macro_targets(place, &open_frames),
            _ => continue,
        };
        let Some(site) = open_frames.site() else {
            continue;
        };
        if place.kind() == "call_expression" {
            caller_by_call.insert(place.id(), site.caller);
        }
        let named = |function: usize| resolver.declared.name_of(function);
        calls.extend(targets.into_iter().filter_map(|target| Some(Call { caller: site.caller, caller_name: named(site.caller)?, target, target_name: named(target)? })));
    }
    append_indirect_rust_calls(tree, &resolver.declared, &caller_by_call, &mut calls);
    reports_of_cycles(&calls)
}
