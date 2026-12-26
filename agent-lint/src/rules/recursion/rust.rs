use super::cycles::{Call, reports_of_cycles};
use super::reaches::Reaches;
use super::rust_names::{CallSite, CalledPath, DeclaredNames, Owner, without_generics};
use super::rust_shadows::record_shadows;
use crate::pattern::Pattern;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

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
}

struct Resolver<'source> {
    declared: DeclaredNames<'source>,
    shadows: Reaches<'source>,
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

impl<'source> OpenFrames<'source> {
    fn module(&self) -> usize {
        self.modules.last().copied().unwrap_or_default()
    }

    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            for name in ended.names {
                self.scopes_by_name.get_mut(name).and_then(Vec::pop);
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
            "source_file" | "block" => {}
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
        self.frames.push(OpenFrame { end: place.range().end, kind: place.kind(), names });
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
                let own_field = callee.field("field").filter(|_| callee.field("value").is_some_and(|value| value.kind() == "self"));
                own_field.map_or_else(Vec::new, |field| self.declared.own_targets(field.text(), &site, None))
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

pub fn recursion_in_rust<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let resolver = Resolver { declared: DeclaredNames::of(tree), shadows: shadows_in(tree) };
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
    for place in tree.places() {
        open_frames.close_before(place.start());
        open_frames.open(place, &resolver.declared);
        let targets = match place.kind() {
            "call_expression" => resolver.call_targets(place, &open_frames),
            "token_tree" => resolver.macro_targets(place, &open_frames),
            _ => continue,
        };
        let Some(site) = open_frames.site() else {
            continue;
        };
        let named = |function: usize| resolver.declared.name_of(function);
        calls.extend(targets.into_iter().filter_map(|target| Some(Call { caller: site.caller, caller_name: named(site.caller)?, target, target_name: named(target)? })));
    }
    reports_of_cycles(&calls)
}
