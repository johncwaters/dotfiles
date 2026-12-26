use super::facts::LoopFacts;
use super::replies::{MAX_PLACES_READ, callee_of};
use super::syntax::LoopSyntax;
use crate::source::syntax::Place;
use std::collections::HashSet;

const DRAWING_CALLS: [&str; 6] = ["pop", "popleft", "popitem", "shift", "next", "pop_front"];
const FILLING_CALLS: [&str; 9] = ["append", "push", "extend", "insert", "add", "appendleft", "unshift", "push_back", "push_front"];
const RAISING_LANGUAGE_KIND: &str = "raise_statement";

pub struct FiniteStores<'source> {
    pub names: HashSet<&'source str>,
    pub one_raises_when_empty: bool,
}

fn arguments_of<'source>(call: Place<'source>) -> impl Iterator<Item = Place<'source>> {
    call.field("arguments").into_iter().flat_map(Place::children).filter(|child| child.is_named())
}

fn store_of<'source>(call: Place<'source>) -> Option<&'source str> {
    let callee = call.field("function")?;
    let owner = callee.first_child().filter(|_| callee.text().contains('.'));
    owner.or_else(|| arguments_of(call).next()).map(Place::text)
}

fn store_in_a_call<'source>(syntax: &LoopSyntax, part: Place<'source>, callees: &[&str]) -> Option<&'source str> {
    let is_wanted = syntax.is_call(part) && callee_of(part).is_some_and(|callee| callees.contains(&callee));
    store_of(part).filter(|_| is_wanted)
}

impl<'source> FiniteStores<'source> {
    pub fn drawn_on_in(facts: &LoopFacts<'source>) -> Self {
        let syntax = facts.syntax;
        let calls = || facts.place.within().take(MAX_PLACES_READ).filter(|part| syntax.is_call(*part) && !facts.is_in_inner_function(part.start()));
        let mut refilled: HashSet<&str> = facts.changes.iter().flat_map(|change| change.names.iter().copied()).collect();
        refilled.extend(calls().filter_map(|call| store_in_a_call(syntax, call, &FILLING_CALLS)));
        let drawn = calls().filter_map(|call| store_in_a_call(syntax, call, &DRAWING_CALLS).map(|name| (name, call))).filter(|(name, _)| !refilled.contains(name));
        let raises_when_empty = |call: Place| {
            let default_count = arguments_of(call).count().saturating_sub(1);
            syntax.raise_kind == RAISING_LANGUAGE_KIND && default_count == 0
        };
        let drawn: Vec<(&str, Place)> = drawn.collect();
        Self { one_raises_when_empty: drawn.iter().any(|(_, call)| raises_when_empty(*call)), names: drawn.into_iter().map(|(name, _)| name).collect() }
    }

    pub fn are_drawn_on_by(&self, syntax: &LoopSyntax, value: Place<'source>) -> bool {
        store_in_a_call(syntax, value, &DRAWING_CALLS).is_some_and(|name| self.names.contains(name))
    }
}
