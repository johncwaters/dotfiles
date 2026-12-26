use super::bounds::Bounds;
use super::facts::{Change, LoopFacts, encloses};
use super::replies::{HARMLESS_BUILTINS, Replies};
use super::syntax::LoopSyntax;
use crate::source::syntax::Place;
use std::collections::HashSet;
use std::ops::Range;

const MAX_TRIES_READ: usize = 8;
const EMPTY_VALUES: [&str; 3] = ["null", "undefined", "None"];
const EQUALITIES: [&str; 4] = ["===", "==", "is", "is not"];
const HARMLESS_OWNERS: [&str; 8] = ["console", "Math", "Object", "Array", "JSON", "String", "Number", "Boolean"];

struct Attempt<'facts, 'source> {
    facts: &'facts LoopFacts<'source>,
    bounds: Bounds<'facts, 'source>,
    condition_names: HashSet<&'source str>,
    awaited_names: HashSet<&'source str>,
    stepped_names: HashSet<&'source str>,
    tried: [Range<usize>; 2],
    first_risk: usize,
    advancing: Option<Range<usize>>,
}

fn condition_names<'source>(facts: &LoopFacts<'source>) -> HashSet<&'source str> {
    let syntax = facts.syntax;
    let is_changing = |part: Place| syntax.is_call(part) || syntax.is_await(part) || syntax.members.contains(&part.kind()) || syntax.changes.iter().any(|shape| shape.kind == part.kind());
    if facts.condition_parts().any(|part| is_changing(part) && !facts.is_followed_call(part)) {
        return HashSet::new();
    }
    facts.condition_parts().filter(|part| syntax.is_name_or_path_read(*part)).map(Place::text).collect()
}

fn awaited_names<'source>(facts: &LoopFacts<'source>) -> HashSet<&'source str> {
    let mut names = HashSet::new();
    for part in facts.condition_parts() {
        if facts.is_followed_call(part) {
            names.extend(part.field("arguments").into_iter().flat_map(|given| facts.syntax.names_read_in(given)));
        }
        if facts.syntax.not_operators.contains(&part.kind()) && part.operator().is_none_or(|operator| operator == "!") {
            names.extend(part.field("argument").map(Place::text));
        }
        let sides: Vec<Place> = part.children().filter(|child| child.is_named()).collect();
        let is_equality = part.children().any(|child| EQUALITIES.contains(&child.text()));
        let is_python = part.kind() == "comparison_operator";
        if is_equality && (is_python || sides.iter().any(|side| EMPTY_VALUES.contains(&side.text()))) {
            names.extend(sides.iter().map(|side| side.text()));
        }
    }
    names
}

fn is_harmless(call: Place, condition_names: &HashSet<&str>) -> bool {
    let Some(callee) = call.field("function") else {
        return false;
    };
    if callee.kind() == "identifier" && HARMLESS_BUILTINS.contains(&callee.text()) {
        return true;
    }
    let owner = callee.field("object").map_or(callee.text(), Place::text);
    condition_names.contains(owner) || HARMLESS_OWNERS.contains(&owner.split('.').next().unwrap_or(owner))
}

impl<'facts, 'source> Attempt<'facts, 'source> {
    fn of(facts: &'facts LoopFacts<'source>, tried: Place<'source>) -> Option<Self> {
        let is_handled = tried.children().any(|child| facts.syntax.catches.contains(&child.kind()));
        let body = tried.field("body").filter(|_| is_handled)?;
        let condition_names = condition_names(facts);
        let statements: Vec<Place> = body.children().filter(|child| child.is_named() && child.kind() != "comment").take(2).collect();
        let otherwise = tried.children().find(|child| child.kind() == "else_clause");
        let run_by_the_try = || body.within().chain(otherwise.into_iter().flat_map(Place::within)).filter(|part| !facts.is_in_inner_function(part.start()));
        let first_await = run_by_the_try().find(|part| facts.syntax.is_await(*part));
        let first_call = || run_by_the_try().find(|part| facts.syntax.is_call(*part) && !is_harmless(*part, &condition_names));
        let first_risk = first_await.or_else(first_call).map_or(usize::MAX, Place::start);
        let bounds = Bounds::of(facts, Replies::default());
        let reset_names: HashSet<&str> = facts.changes.iter().filter(|change| !change.is_step && !change.is_in_inner_function).flat_map(|change| change.names.iter().copied()).collect();
        let stepped_names = facts.changes.iter().filter(|change| change.is_step).flat_map(|change| change.names.iter().copied()).filter(|name| !reset_names.contains(name)).collect();
        Some(Self {
            facts,
            bounds,
            awaited_names: awaited_names(facts),
            stepped_names,
            tried: [body.range(), otherwise.unwrap_or(body).range()],
            first_risk,
            advancing: statements.first().filter(|_| statements.len() > 1).map(|statement| statement.range()),
            condition_names,
        })
    }

    fn tried_part_around(&self, range: &Range<usize>) -> Option<&Range<usize>> {
        self.tried.iter().find(|tried| encloses(tried, range))
    }

    fn needs_success(&self, change: &Change<'source>) -> bool {
        let range = change.place.range();
        let Some(tried) = self.tried_part_around(&range).filter(|_| !change.is_step && range.end > self.first_risk) else {
            return false;
        };
        let is_awaited = change.names.iter().any(|name| self.awaited_names.contains(name));
        let is_advancing = self.advancing.as_ref().is_some_and(|advancing| encloses(advancing, &range));
        is_awaited || !is_advancing && self.facts.guards_of(change.place, tried).is_empty()
    }

    fn ends_only_inside(&self) -> bool {
        let is_read = |change: &&Change| change.names.iter().any(|name| self.condition_names.contains(name));
        let changes: Vec<&Change> = self.facts.changes.iter().filter(is_read).collect();
        let changed_names: HashSet<&str> = changes.iter().flat_map(|change| change.names.iter().copied()).collect();
        !self.condition_names.is_empty() && self.condition_names.is_subset(&changed_names) && changes.iter().all(|change| self.needs_success(change))
    }

    fn is_reached_after_failure(&self, way_out: Place<'source>) -> bool {
        let all_guards = self.facts.guards_of(way_out, &self.facts.place.range());
        if all_guards.iter().filter_map(|guard| LoopSyntax::condition_of(*guard)).any(|condition| self.bounds.guard_is_broken_cap(condition)) {
            return false;
        }
        let range = way_out.range();
        let Some(tried) = self.tried_part_around(&range) else {
            return true;
        };
        if way_out.kind() == self.facts.syntax.raise_kind {
            return false;
        }
        let guards = self.facts.guards_of(way_out, tried);
        let mut guard_names = guards.iter().filter_map(|guard| guard.field("condition")).flat_map(|condition| self.facts.syntax.names_read_in(condition));
        range.end <= self.first_risk || guard_names.any(|name| self.stepped_names.contains(name)) || !guards.is_empty() && self.awaited_names.is_empty()
    }
}

pub fn ends_only_when_its_try_succeeds(facts: &LoopFacts) -> bool {
    let names = condition_names(facts);
    let Some(first_change) = facts.changes.iter().find(|change| change.names.iter().any(|name| names.contains(name))) else {
        return false;
    };
    let candidates = facts.tries.iter().filter(|tried| encloses(&tried.range(), &first_change.place.range())).take(MAX_TRIES_READ);
    let mut attempts = candidates.filter_map(|tried| Attempt::of(facts, *tried));
    attempts.any(|attempt| attempt.ends_only_inside() && !facts.ways_out.iter().any(|way_out| attempt.is_reached_after_failure(*way_out)))
}
