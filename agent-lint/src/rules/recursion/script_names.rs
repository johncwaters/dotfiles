use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const FUNCTIONS: [&str; 6] = ["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition"];
const DECLARED_FUNCTIONS: [&str; 2] = ["function_declaration", "generator_function_declaration"];
const CLASSES: [&str; 3] = ["class_declaration", "abstract_class_declaration", "class"];
const MEMBER_NAMES: [&str; 2] = ["property_identifier", "private_property_identifier"];
const DEFERRING_CALLS: [&str; 8] = ["setTimeout", "setInterval", "setImmediate", "queueMicrotask", "nextTick", "requestAnimationFrame", "requestIdleCallback", "addEventListener"];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Receiver {
    owner: usize,
    is_static: bool,
}

#[derive(Default)]
pub struct DeclaredNames<'source> {
    functions_by_scope: HashMap<usize, HashMap<&'source str, Option<usize>>>,
    members: HashMap<(Receiver, &'source str), usize>,
    receiver_by_frame: HashMap<usize, Receiver>,
    receiver_by_name: HashMap<&'source str, Receiver>,
    name_by_function: HashMap<usize, &'source str>,
    deferred_functions: HashSet<usize>,
}

pub fn is_function(place: Place) -> bool {
    place.is_named() && FUNCTIONS.contains(&place.kind())
}

pub fn is_class_member(place: Place) -> bool {
    matches!(place.kind(), "public_field_definition" | "class_static_block")
}

pub fn names_bound_by(pattern: Option<Place<'_>>) -> Vec<&str> {
    let bound = pattern.into_iter().flat_map(Place::within).filter(|place| matches!(place.kind(), "identifier" | "shorthand_property_identifier_pattern"));
    bound.map(Place::text).collect()
}

fn is_static(member: Place) -> bool {
    member.children().any(|child| child.kind() == "static")
}

fn unwrapped(value: Place<'_>) -> Option<Place<'_>> {
    let inner = |outer: &Place<'_>| matches!(outer.kind(), "parenthesized_expression" | "as_expression" | "satisfies_expression" | "non_null_expression");
    std::iter::successors(Some(value), |outer| if inner(outer) { outer.children().find(|child| child.is_named()) } else { None }).last()
}

fn member_holding(function: Place<'_>) -> Option<Place<'_>> {
    if function.kind() == "method_definition" {
        return Some(function);
    }
    function.parent().filter(|holder| matches!(holder.kind(), "public_field_definition" | "pair"))
}

fn is_deferred(function: Place) -> bool {
    let callee = function.parent().filter(|passed| passed.kind() == "arguments").and_then(Place::parent).and_then(|call| call.field("function"));
    callee.is_some_and(|called| DEFERRING_CALLS.contains(&called.field("property").unwrap_or(called).text()))
}

impl<'source> DeclaredNames<'source> {
    pub fn of(tree: &'source SyntaxTree<'source>) -> Self {
        let mut declared = Self::default();
        let mut functions = Vec::new();
        let mut open_scopes: Vec<(usize, usize)> = Vec::new();
        for place in tree.places() {
            while open_scopes.pop_if(|(_, end)| *end <= place.start()).is_some() {}
            let scope = open_scopes.last().map_or(0, |(scope, _)| *scope);
            declared.record(place, scope);
            if is_function(place) {
                functions.push((place, scope));
                open_scopes.push((place.id(), place.range().end));
            }
        }
        for (function, scope) in functions {
            declared.record_function(function, scope);
        }
        declared
    }

    fn bind(&mut self, scope: usize, name: &'source str, function: Option<usize>) {
        self.functions_by_scope.entry(scope).or_default().insert(name, function);
    }

    fn record(&mut self, place: Place<'source>, scope: usize) {
        match place.kind() {
            "public_field_definition" => {
                self.receiver_by_frame.extend(place.parent().map(|owner| (place.id(), Receiver { owner: owner.id(), is_static: is_static(place) })));
            }
            "for_in_statement" if place.field("kind").is_some() => {
                for name in names_bound_by(place.field("left")) {
                    self.bind(scope, name, None);
                }
            }
            "variable_declarator" => self.record_declarator(place, scope),
            _ if place.is_named() && CLASSES.contains(&place.kind()) => self.record_class(place.field("name"), place),
            _ => {}
        }
    }

    fn record_class(&mut self, name: Option<Place<'source>>, class: Place<'source>) {
        let body = class.field("body");
        self.receiver_by_name.extend(name.zip(body).map(|(named, members)| (named.text(), Receiver { owner: members.id(), is_static: true })));
    }

    fn record_declarator(&mut self, declarator: Place<'source>, scope: usize) {
        let value = declarator.field("value").and_then(unwrapped);
        let function = value.filter(|held| is_function(*held)).map(Place::id);
        for name in names_bound_by(declarator.field("name")) {
            self.bind(scope, name, function);
        }
        let (Some(name), Some(held)) = (declarator.field("name"), value) else {
            return;
        };
        match held.kind() {
            "object" => {
                self.receiver_by_name.insert(name.text(), Receiver { owner: held.id(), is_static: false });
            }
            "class" => self.record_class(Some(name), held),
            _ => self.name_by_function.extend(function.map(|known| (known, name.text()))),
        }
    }

    fn record_function(&mut self, function: Place<'source>, scope: usize) {
        if is_deferred(function) {
            self.deferred_functions.insert(function.id());
        }
        if let Some((holder, owner)) = member_holding(function).and_then(|holder| Some((holder, holder.parent()?))) {
            let receiver = Receiver { owner: owner.id(), is_static: is_static(holder) };
            self.receiver_by_frame.insert(function.id(), receiver);
            if let Some(name) = holder.field("name").or_else(|| holder.field("key")).filter(|name| MEMBER_NAMES.contains(&name.kind())) {
                self.members.insert((receiver, name.text()), function.id());
                self.name_by_function.insert(function.id(), name.text());
                return;
            }
        }
        let Some(own_name) = function.field("name").filter(|name| name.kind() == "identifier") else {
            return;
        };
        self.name_by_function.entry(function.id()).or_insert(own_name.text());
        if DECLARED_FUNCTIONS.contains(&function.kind()) {
            self.bind(scope, own_name.text(), Some(function.id()));
        }
    }

    pub fn names_in_scope(&self, scope: usize) -> impl Iterator<Item = (&'source str, Option<usize>)> {
        self.functions_by_scope.get(&scope).into_iter().flatten().map(|(name, function)| (*name, *function))
    }

    pub fn receiver_of_frame(&self, frame: usize) -> Option<Receiver> {
        self.receiver_by_frame.get(&frame).copied()
    }

    pub fn receiver_named(&self, name: &str) -> Option<Receiver> {
        self.receiver_by_name.get(name).copied()
    }

    pub fn member_of(&self, receiver: Receiver, name: &str) -> Option<usize> {
        self.members.get(&(receiver, name)).copied()
    }

    pub fn name_of(&self, function: usize) -> Option<&'source str> {
        self.name_by_function.get(&function).copied()
    }

    pub fn is_deferred(&self, function: usize) -> bool {
        self.deferred_functions.contains(&function)
    }
}
