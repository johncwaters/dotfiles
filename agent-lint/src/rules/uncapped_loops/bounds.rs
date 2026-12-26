use super::facts::{Change, LoopFacts, StepDirection};
use super::finite_stores::FiniteStores;
use super::replies::{MAX_PLACES_READ, Replies, callee_of, grows_itself};
use super::syntax::LoopSyntax;
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use std::collections::{HashMap, HashSet};

const MAX_HOLDERS_READ: usize = 16;
const SIZES: [&str; 5] = ["length", "size", "len", "count", "byteLength"];
const COMPARING_OPERATORS: [&str; 10] = ["<", ">", "<=", ">=", "==", "===", "!=", "!==", "is", "is not"];
pub const INSPECTING_CALLS: [&str; 17] =
    ["is_some", "is_none", "is_ok", "is_err", "is_empty", "as_ref", "as_deref", "as_str", "as_mut", "take", "clone", "len", "bool", "Boolean", "get", "trim", "strip"];
pub const EMPTY_VALUES: [&str; 7] = ["null", "undefined", "None", "false", "False", "\"\"", "''"];
static CLOCK_WORD: Pattern = Pattern::new(r"(?i)^now$|elapsed|monotonic|perf_counter|deadline|timed_?out|budget|remaining|exhausted|too_?many(?!_?requests)");
static CAP_WORD: Pattern = Pattern::new(r"(?i)attempt|retries|\bmax|_max|limit");
static RATE_LIMIT: Pattern = Pattern::new(r"(?i)rate_?limit");

#[derive(Clone, Copy)]
struct ResetCounter {
    reset_value: Option<i64>,
    step_count: usize,
    up_steps: i64,
    down_steps: i64,
    step_direction: StepDirection,
}

pub struct Bounds<'facts, 'source> {
    pub facts: &'facts LoopFacts<'source>,
    pub replies: Replies<'source>,
    counters: HashSet<&'source str>,
    step_directions: HashMap<&'source str, StepDirection>,
    pass_reset_counters: HashMap<&'source str, ResetCounter>,
    zero_step_names: HashSet<&'source str>,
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

fn is_reset_assignment(syntax: &LoopSyntax, change: &Change) -> bool {
    !change.is_step && !change.is_in_inner_function && change.is_on_every_pass && !grows_itself(syntax, change) && change.value.is_some_and(is_plain_constant_value)
}

pub fn names_a_cap_or_a_clock(word: &str) -> bool {
    !RATE_LIMIT.matches(word) && (CLOCK_WORD.matches(word) || CAP_WORD.matches(word))
}

fn merge_direction(existing: StepDirection, next: StepDirection) -> StepDirection {
    if existing == next { existing } else { StepDirection::Unknown }
}

fn collect_step_directions<'source>(facts: &LoopFacts<'source>) -> HashMap<&'source str, StepDirection> {
    let mut directions = HashMap::new();
    let steps = facts.changes.iter().filter(|change| change.is_step && !change.is_in_inner_function && !change.is_in_inner_loop);
    for (name, direction) in steps.flat_map(|change| change.names.iter().copied().map(move |name| (name, change.step_direction))) {
        directions.entry(name).and_modify(|existing| *existing = merge_direction(*existing, direction)).or_insert(direction);
    }
    directions
}

fn comparison_operator(holder: Place<'_>) -> Option<&str> {
    holder.children().find(|child| COMPARING_OPERATORS.contains(&child.text())).map(Place::text)
}

fn required_direction_for(operator: &str, is_on_left: bool, is_break_guard: bool) -> Option<StepDirection> {
    let needs_up_for_continue = match (operator, is_on_left) {
        ("<" | "<=", true) | (">" | ">=", false) => true,
        (">" | ">=", true) | ("<" | "<=", false) => false,
        _ => return None,
    };
    let needs_up = needs_up_for_continue != is_break_guard;
    Some(if needs_up { StepDirection::Up } else { StepDirection::Down })
}

fn parse_signed_int(text: &str) -> Option<i64> {
    text.trim().replace('_', "").parse::<i64>().ok()
}

fn is_plain_constant_value(value: Place<'_>) -> bool {
    let text = value.text().trim();
    parse_signed_int(text).is_some() || (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_'))
}

fn step_magnitude(change: &Change<'_>) -> i64 {
    if change.place.kind() == "update_expression" {
        return 1;
    }
    let Some(value) = change.value else {
        return 1;
    };
    if let Some(number) = parse_signed_int(value.text()) {
        return number.abs().max(1);
    }
    value.children().filter(|child| child.is_named()).find_map(|child| parse_signed_int(child.text())).map_or(1, |number| number.abs().max(1))
}

fn apply_outer_step(counter: &mut ResetCounter, direction: StepDirection, amount: i64) {
    counter.step_direction = if counter.step_count == 0 { direction } else { merge_direction(counter.step_direction, direction) };
    counter.step_count += 1;
    if direction == StepDirection::Up {
        counter.up_steps = counter.up_steps.saturating_add(amount);
    }
    if direction == StepDirection::Down {
        counter.down_steps = counter.down_steps.saturating_add(amount);
    }
}

fn apply_outer_steps<'source>(facts: &LoopFacts<'source>, counters: &mut HashMap<&'source str, ResetCounter>) {
    for change in facts.changes.iter().filter(|change| change.is_step && !change.is_in_inner_function && !change.is_in_inner_loop) {
        let amount = step_magnitude(change);
        for &name in &change.names {
            if let Some(counter) = counters.get_mut(name) {
                apply_outer_step(counter, change.step_direction, amount);
            }
        }
    }
}

fn collect_pass_reset_counters<'source>(facts: &LoopFacts<'source>) -> HashMap<&'source str, ResetCounter> {
    let mut resets: HashMap<&'source str, Option<i64>> = HashMap::new();
    let mut disqualified: HashSet<&'source str> = HashSet::new();
    for change in facts.changes.iter().filter(|change| !change.is_in_inner_function) {
        if change.is_step {
            if change.is_in_inner_loop {
                disqualified.extend(change.names.iter().copied());
            }
            continue;
        }
        let is_constant_reset = !grows_itself(facts.syntax, change) && change.value.is_some_and(is_plain_constant_value);
        let is_every_pass = change.is_on_every_pass && !facts.syntax.loops.contains(&change.place.kind());
        if is_constant_reset && is_every_pass {
            let literal = change.value.and_then(|value| parse_signed_int(value.text()));
            resets.extend(change.names.iter().copied().map(|name| (name, literal)));
            continue;
        }
        if !is_constant_reset || change.is_in_inner_loop {
            disqualified.extend(change.names.iter().copied());
        }
    }
    let mut counters: HashMap<&'source str, ResetCounter> = resets
        .into_iter()
        .filter(|(name, _)| !disqualified.contains(name))
        .map(|(name, reset_value)| (name, ResetCounter { reset_value, step_count: 0, up_steps: 0, down_steps: 0, step_direction: StepDirection::Unknown }))
        .collect();
    apply_outer_steps(facts, &mut counters);
    counters
}

fn is_unreachable_reset_comparison(counter: &ResetCounter, operator: &str, is_on_left: bool, other: Place<'_>) -> bool {
    if let (Some(start), Some(bound)) = (counter.reset_value, parse_signed_int(other.text())) {
        let max_val = start.saturating_add(counter.up_steps);
        let min_val = start.saturating_sub(counter.down_steps);
        return match (operator, is_on_left) {
            (">=", true) | ("<=", false) => max_val < bound,
            (">", true) | ("<", false) => max_val <= bound,
            ("<=", true) | (">=", false) => min_val > bound,
            ("<", true) | (">", false) => min_val >= bound,
            ("==" | "===", _) => bound < min_val || bound > max_val,
            _ => false,
        };
    }
    if counter.step_count > 1 {
        return false;
    }
    let matches_step_dir = required_direction_for(operator, is_on_left, true).is_some_and(|needed| needed == counter.step_direction);
    let is_cap_equality = matches!(operator, "==" | "===") && counter.step_direction != StepDirection::Unknown;
    let is_unstepped_cap = counter.step_count == 0 && required_direction_for(operator, is_on_left, true).is_some() && (CAP_WORD.matches(other.text()) || counter.reset_value == Some(0));
    matches_step_dir || is_cap_equality || is_unstepped_cap
}

fn is_disjunction_around(comparison: Place<'_>, condition: Place<'_>) -> bool {
    holders_of(comparison, condition).any(|(holder, _)| {
        let op = holder.operator().or_else(|| holder.children().find(|child| matches!(child.text(), "or" | "||")).map(Place::text));
        matches!(op, Some("or" | "||"))
    })
}

impl<'facts, 'source> Bounds<'facts, 'source> {
    pub fn of(facts: &'facts LoopFacts<'source>, replies: Replies<'source>) -> Self {
        let syntax = facts.syntax;
        let names_of = |changes: Vec<&Change<'source>>| -> HashSet<&'source str> { changes.into_iter().flat_map(|change| change.names.iter().copied()).collect() };
        let stepped_names = names_of(facts.changes.iter().filter(|change| change.is_step).collect());
        let zero_step_raw = names_of(facts.changes.iter().filter(|change| change.is_zero_step && !change.is_in_inner_function).collect());
        let zero_step_names: HashSet<&str> = zero_step_raw.difference(&stepped_names).copied().collect();
        let fresh_names = names_of(facts.changes.iter().filter(|change| is_given_anew(syntax, change)).collect());
        let reset_names = names_of(facts.changes.iter().filter(|change| is_reset_assignment(syntax, change)).collect());
        let loop_targets = names_of(facts.changes.iter().filter(|change| syntax.loops.contains(&change.place.kind())).collect());
        let restarted_names: HashSet<&str> = stepped_names.intersection(&reset_names).chain(&loop_targets).copied().collect();
        let stores = FiniteStores::drawn_on_in(facts);
        let counters = stepped_names.difference(&reset_names).chain(&stores.names).copied().collect();
        let step_directions = collect_step_directions(facts);
        let pass_reset_counters = collect_pass_reset_counters(facts);
        let mut bounds =
            Self { facts, replies, counters, step_directions, pass_reset_counters, zero_step_names, fresh_names, restarted_names, is_ended_by_an_empty_store: stores.one_raises_when_empty };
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

    fn direct_comparison_of(&self, part: Place<'source>, condition: Place<'source>) -> Option<(Place<'source>, Place<'source>, bool)> {
        let mut current = part;
        let mut is_negated = false;
        for _ in 0..MAX_HOLDERS_READ {
            if current.id() == condition.id() {
                return None;
            }
            let holder = current.parent()?;
            if self.facts.syntax.comparisons.contains(&holder.kind()) && comparison_operator(holder).is_some() {
                return Some((holder, current, is_negated));
            }
            let is_subtracted =
                matches!(holder.kind(), "binary_expression" | "binary_operator") && holder.operator() == Some("-") && holder.field("right").is_some_and(|right| right.id() == current.id());
            let is_unary_minus = holder.kind() == "unary_expression" && holder.operator() == Some("-");
            if is_subtracted || is_unary_minus {
                is_negated = !is_negated;
            }
            let is_transparent = matches!(holder.kind(), "parenthesized_expression" | "unary_expression")
                || (matches!(holder.kind(), "binary_expression" | "binary_operator") && matches!(holder.operator(), Some("+" | "-")));
            if !is_transparent {
                return None;
            }
            current = holder;
        }
        None
    }

    fn direction_match_in(&self, part: Place<'source>, condition: Place<'source>, is_break_guard: bool) -> Option<bool> {
        let &actual = self.step_directions.get(part.text()).filter(|dir| **dir != StepDirection::Unknown)?;
        let (holder, held, is_negated) = self.direct_comparison_of(part, condition)?;
        let operator = comparison_operator(holder)?;
        let first_named = holder.children().find(|child| child.is_named());
        let is_on_left = first_named.is_some_and(|first| first.id() == held.id()) ^ is_negated;
        required_direction_for(operator, is_on_left, is_break_guard).map(|needed| actual == needed)
    }

    fn steps_away_in(&self, part: Place<'source>, condition: Place<'source>, is_break_guard: bool) -> bool {
        self.direction_match_in(part, condition, is_break_guard) == Some(false)
    }

    fn has_valid_bound_for(&self, name: &str, condition: Place<'source>, is_break_guard: bool) -> bool {
        condition.within().take(MAX_PLACES_READ).any(|part| self.facts.syntax.is_name_read(part) && part.text() == name && self.direction_match_in(part, condition, is_break_guard) == Some(true))
    }

    pub fn broken_counters_in(&self, condition: Place<'source>, is_break_guard: bool) -> HashSet<&'source str> {
        let mut broken = HashSet::new();
        for part in condition.within().take(MAX_PLACES_READ) {
            if !self.facts.syntax.is_name_read(part) || self.direct_comparison_of(part, condition).is_none() {
                continue;
            }
            let is_stepping_away = self.steps_away_in(part, condition, is_break_guard) && !self.has_valid_bound_for(part.text(), condition, is_break_guard);
            if self.restarted_names.contains(part.text()) || self.pass_reset_counters.contains_key(part.text()) || self.zero_step_names.contains(part.text()) || is_stepping_away {
                broken.insert(part.text());
            }
        }
        broken
    }

    pub fn guard_is_broken_cap(&self, condition: Place<'source>) -> bool {
        for part in condition.within().take(MAX_PLACES_READ) {
            if !self.facts.syntax.is_name_read(part) {
                continue;
            }
            let Some((holder, held, is_negated)) = self.direct_comparison_of(part, condition) else {
                continue;
            };
            if is_disjunction_around(holder, condition) {
                continue;
            }
            let named: Vec<Place> = holder.children().filter(|child| child.is_named()).collect();
            let Some(other) = named.iter().copied().find(|side| side.id() != held.id()) else {
                continue;
            };
            let is_named_cap = CAP_WORD.matches(part.text()) || CAP_WORD.matches(other.text());
            if self.zero_step_names.contains(part.text()) {
                return true;
            }
            if is_named_cap && self.steps_away_in(part, condition, true) && !self.has_valid_bound_for(part.text(), condition, true) {
                return true;
            }
            let Some(counter) = self.pass_reset_counters.get(part.text()) else {
                continue;
            };
            if !is_named_cap && parse_signed_int(other.text()).is_none() {
                continue;
            }
            let Some(operator) = comparison_operator(holder) else {
                continue;
            };
            let is_on_left = named.first().is_some_and(|first| first.id() == held.id()) ^ is_negated;
            if is_unreachable_reset_comparison(counter, operator, is_on_left, other) {
                return true;
            }
        }
        false
    }

    pub fn has_broken_guard_cap(&self) -> bool {
        if self.end_the_loop() || self.counts_in(self.facts.condition, false) {
            return false;
        }
        let has_call_or_await = self.facts.place.within().take(MAX_PLACES_READ).any(|part| self.facts.syntax.is_await(part) || self.facts.syntax.is_call(part));
        if !has_call_or_await {
            return false;
        }
        self.facts
            .ways_out
            .iter()
            .any(|way_out| self.facts.guards_of(*way_out, &self.facts.place.range()).into_iter().filter_map(LoopSyntax::condition_of).any(|condition| self.guard_is_broken_cap(condition)))
    }

    pub fn has_broken_header_cap(&self) -> bool {
        let broken = self.broken_counters_in(self.facts.condition, false);
        if broken.is_empty() || self.end_the_loop() {
            return false;
        }
        let has_valid_counter_in_header = self
            .facts
            .condition
            .within()
            .take(MAX_PLACES_READ)
            .any(|part| self.facts.syntax.is_name_read(part) && !broken.contains(part.text()) && self.counters.contains(part.text()) && !self.steps_away_in(part, self.facts.condition, false));
        if has_valid_counter_in_header {
            return false;
        }
        let steps_away = self
            .facts
            .condition
            .within()
            .take(MAX_PLACES_READ)
            .any(|part| self.facts.syntax.is_name_read(part) && self.steps_away_in(part, self.facts.condition, false) && !self.has_valid_bound_for(part.text(), self.facts.condition, false));
        steps_away || self.facts.place.within().take(MAX_PLACES_READ).any(|part| self.facts.syntax.is_await(part) || self.facts.syntax.is_call(part))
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

    fn measures_the_loop(&self, side: Place<'source>, condition: Place<'source>, is_break_guard: bool) -> bool {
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
            syntax.is_name_read(part) && !SIZES.contains(&part.text()) && !self.restarted_names.contains(part.text()) && !self.steps_away_in(part, condition, is_break_guard)
        })
    }

    fn names_a_bound(&self, part: Place<'source>, condition: Place<'source>, is_break_guard: bool) -> bool {
        let word = part.text();
        if !part.is_named() || part.first_child().is_some() || RATE_LIMIT.matches(word) || self.restarted_names.contains(word) {
            return false;
        }
        if CLOCK_WORD.matches(word) {
            return true;
        }
        let compares = |holder: Place| self.facts.syntax.comparisons.contains(&holder.kind()) && comparison_operator(holder).is_some();
        let compared = holders_of(part, condition).find(|(holder, _)| compares(*holder));
        CAP_WORD.matches(word)
            && compared.is_none_or(|(holder, held)| holder.children().filter(|side| side.is_named() && side.id() != held.id()).any(|side| self.measures_the_loop(side, condition, is_break_guard)))
    }

    fn counts_in(&self, condition: Place<'source>, is_break_guard: bool) -> bool {
        let mut read_until = condition.start();
        for part in condition.within().take(MAX_PLACES_READ).filter(|part| part.range().end > part.start()) {
            if part.start() < read_until {
                continue;
            }
            if self.is_part_of_a_reply(part) {
                read_until = part.range().end;
                continue;
            }
            let is_valid_counter = self.is_a_counter(part) && !self.steps_away_in(part, condition, is_break_guard);
            if is_valid_counter || self.names_a_bound(part, condition, is_break_guard) {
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
        guards.into_iter().filter_map(LoopSyntax::condition_of).any(|condition| self.counts_in(condition, true))
    }

    pub fn end_the_loop(&self) -> bool {
        let body_id = self.facts.place.field("body").map(Place::id);
        let always_leaves = |way_out: &Place| way_out.parent().is_some_and(|parent| Some(parent.id()) == body_id);
        let is_emptied_at_a_cap = |change: &Change<'source>| change.value.is_some_and(|value| EMPTY_VALUES.contains(&value.text())) && self.is_counted(change.place);
        self.is_ended_by_an_empty_store
            || self.facts.changes.iter().any(is_emptied_at_a_cap)
            || self.facts.assertions.iter().any(|assertion| self.counts_in(*assertion, false))
            || self.facts.ways_out.iter().any(|way_out| always_leaves(way_out) || self.is_counted(*way_out))
    }
}
