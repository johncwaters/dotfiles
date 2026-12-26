use super::facts::{Change, LoopFacts};
use super::finite_stores::FiniteStores;
use super::replies::{MAX_PLACES_READ, Replies, callee_of, grows_itself};
use super::syntax::LoopSyntax;
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use std::collections::HashSet;

const MAX_HOLDERS_READ: usize = 16;
const SIZES: [&str; 5] = ["length", "size", "len", "count", "byteLength"];
const COMPARING_OPERATORS: [&str; 10] = ["<", ">", "<=", ">=", "==", "===", "!=", "!==", "is", "is not"];
pub const INSPECTING_CALLS: [&str; 17] =
    ["is_some", "is_none", "is_ok", "is_err", "is_empty", "as_ref", "as_deref", "as_str", "as_mut", "take", "clone", "len", "bool", "Boolean", "get", "trim", "strip"];
pub const EMPTY_VALUES: [&str; 7] = ["null", "undefined", "None", "false", "False", "\"\"", "''"];
static CLOCK_WORD: Pattern = Pattern::new(r"(?i)^now$|elapsed|monotonic|perf_counter|deadline|timed_?out|budget|remaining|exhausted|too_?many(?!_?requests)");
static CAP_WORD: Pattern = Pattern::new(r"(?i)attempt|retries|\bmax|_max|limit");
static RATE_LIMIT: Pattern = Pattern::new(r"(?i)rate_?limit");

pub struct Bounds<'facts, 'source> {
    pub facts: &'facts LoopFacts<'source>,
    pub replies: Replies<'source>,
    counters: HashSet<&'source str>,
    fresh_names: HashSet<&'source str>,
    restarted_names: HashSet<&'source str>,
    is_ended_by_an_empty_store: bool,
}

fn holders_of<'source>(place: Place<'source>, outermost: Place<'source>) -> impl Iterator<Item = (Place<'source>, Place<'source>)> {
    let is_inside = move |held: &Place<'source>| held.id() != outermost.id();
    let held = std::iter::successors(Some(place), |known| known.parent()).take_while(is_inside).take(MAX_HOLDERS_READ);
    held.filter_map(|known| known.parent().map(|holder| (holder, known)))
}

fn is_given_anew(syntax: &LoopSyntax, change: &Change) -> bool {
    let is_run_every_pass = !change.is_guarded || syntax.declarations.contains(&change.place.kind());
    !change.is_step && !change.is_in_inner_function && is_run_every_pass && !grows_itself(syntax, change)
}

pub fn names_a_cap_or_a_clock(word: &str) -> bool {
    !RATE_LIMIT.matches(word) && (CLOCK_WORD.matches(word) || CAP_WORD.matches(word))
}

impl<'facts, 'source> Bounds<'facts, 'source> {
    pub fn of(facts: &'facts LoopFacts<'source>, replies: Replies<'source>) -> Self {
        let syntax = facts.syntax;
        let names_of = |changes: Vec<&Change<'source>>| -> HashSet<&'source str> { changes.into_iter().flat_map(|change| change.names.iter().copied()).collect() };
        let stepped_names = names_of(facts.changes.iter().filter(|change| change.is_step).collect());
        let fresh_names = names_of(facts.changes.iter().filter(|change| is_given_anew(syntax, change)).collect());
        let loop_targets = names_of(facts.changes.iter().filter(|change| syntax.loops.contains(&change.place.kind())).collect());
        let restarted_names = stepped_names.intersection(&fresh_names).chain(&loop_targets).copied().collect();
        let stores = FiniteStores::drawn_on_in(facts);
        let counters = stepped_names.difference(&fresh_names).chain(&stores.names).copied().collect();
        let mut bounds = Self { facts, replies, counters, fresh_names, restarted_names, is_ended_by_an_empty_store: stores.one_raises_when_empty };
        for change in &facts.changes {
            let parts = || change.value.into_iter().flat_map(Place::within).take(MAX_PLACES_READ);
            let asks = parts().any(|part| syntax.is_await(part) || syntax.is_call(part) && callee_of(part).is_none_or(|callee| !INSPECTING_CALLS.contains(&callee)));
            let is_drawn = change.value.is_some_and(|value| stores.are_drawn_on_by(syntax, value));
            if is_drawn || !asks && parts().any(|part| bounds.is_a_counter(part)) {
                bounds.counters.extend(change.names.iter().filter(|name| !bounds.restarted_names.contains(*name)));
            }
        }
        bounds
    }

    fn is_a_counter(&self, part: Place<'source>) -> bool {
        let syntax = self.facts.syntax;
        let is_counted_name = syntax.is_name_or_path_read(part) && self.counters.contains(part.text());
        let is_size = SIZES.contains(&part.text()) && !part.is_field("object");
        let measured = part.parent().filter(|_| is_size).and_then(|owner| owner.field("object").or_else(|| owner.field("value")).or_else(|| owner.field("arguments")));
        is_counted_name || measured.is_some_and(|known| !syntax.names_read_in(known).take(MAX_PLACES_READ).any(|name| self.replies.holds(name) || self.fresh_names.contains(name)))
    }

    fn is_part_of_a_reply(&self, part: Place<'source>) -> bool {
        let syntax = self.facts.syntax;
        let is_held = |known: Place| syntax.is_name_or_path_read(known) && self.replies.holds(known.text());
        let mut openings = std::iter::successors(Some(part), |known| known.first_child().filter(|_| syntax.is_member(*known) || syntax.is_call(*known))).take(MAX_HOLDERS_READ);
        openings.any(is_held)
    }

    fn measures_the_loop(&self, side: Place<'source>) -> bool {
        let syntax = self.facts.syntax;
        let mut read_until = side.start();
        side.within().take(MAX_PLACES_READ).any(|part| {
            if part.start() < read_until {
                return false;
            }
            if self.is_part_of_a_reply(part) {
                read_until = part.range().end;
                return false;
            }
            syntax.is_name_read(part) && !SIZES.contains(&part.text()) && !self.restarted_names.contains(part.text())
        })
    }

    fn names_a_bound(&self, part: Place<'source>, condition: Place<'source>) -> bool {
        let word = part.text();
        if !part.is_named() || part.first_child().is_some() || RATE_LIMIT.matches(word) || self.restarted_names.contains(word) {
            return false;
        }
        if CLOCK_WORD.matches(word) {
            return true;
        }
        let compares = |holder: Place| self.facts.syntax.comparisons.contains(&holder.kind()) && holder.children().any(|child| COMPARING_OPERATORS.contains(&child.text()));
        let compared = holders_of(part, condition).find(|(holder, _)| compares(*holder));
        CAP_WORD.matches(word) && compared.is_none_or(|(holder, held)| holder.children().filter(|side| side.is_named() && side.id() != held.id()).any(|side| self.measures_the_loop(side)))
    }

    fn counts_in(&self, condition: Place<'source>) -> bool {
        let mut read_until = condition.start();
        for part in condition.within().take(MAX_PLACES_READ).filter(|part| part.range().end > part.start()) {
            if part.start() < read_until {
                continue;
            }
            if self.is_part_of_a_reply(part) {
                read_until = part.range().end;
                continue;
            }
            if self.is_a_counter(part) || self.names_a_bound(part, condition) {
                return true;
            }
        }
        false
    }

    pub fn is_capped_in(&self, value: Place<'source>) -> bool {
        let syntax = self.facts.syntax;
        let mut asked_until = value.start();
        for part in value.within().take(MAX_PLACES_READ).filter(|part| part.range().end > part.start()) {
            let asks = syntax.is_await(part) || syntax.is_call(part) && callee_of(part).is_none_or(|callee| !INSPECTING_CALLS.contains(&callee));
            if asks {
                asked_until = asked_until.max(part.range().end);
            }
            if part.start() >= asked_until && self.is_a_counter(part) {
                return true;
            }
        }
        false
    }

    fn is_counted(&self, place: Place<'source>) -> bool {
        let guards = self.facts.guards_of(place, &self.facts.place.range());
        guards.into_iter().filter_map(LoopSyntax::condition_of).any(|condition| self.counts_in(condition))
    }

    pub fn end_the_loop(&self) -> bool {
        let body_id = self.facts.place.field("body").map(Place::id);
        let always_leaves = |way_out: &Place| way_out.parent().is_some_and(|parent| Some(parent.id()) == body_id);
        let is_emptied_at_a_cap = |change: &Change<'source>| change.value.is_some_and(|value| EMPTY_VALUES.contains(&value.text())) && self.is_counted(change.place);
        self.is_ended_by_an_empty_store
            || self.facts.changes.iter().any(is_emptied_at_a_cap)
            || self.facts.assertions.iter().any(|assertion| self.counts_in(*assertion))
            || self.facts.ways_out.iter().any(|way_out| always_leaves(way_out) || self.is_counted(*way_out))
    }
}
