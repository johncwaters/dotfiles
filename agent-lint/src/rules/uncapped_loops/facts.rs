use super::helpers::{Followed, Helpers};
use super::syntax::LoopSyntax;
use crate::source::syntax::Place;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepDirection {
    Up,
    Down,
    Unknown,
}

pub struct Change<'source> {
    pub names: Vec<&'source str>,
    pub place: Place<'source>,
    pub value: Option<Place<'source>>,
    pub is_step: bool,
    pub is_zero_step: bool,
    pub step_direction: StepDirection,
    pub is_guarded: bool,
    pub is_on_every_pass: bool,
    pub is_in_inner_loop: bool,
    pub is_in_inner_function: bool,
}

pub struct LoopFacts<'source> {
    pub syntax: &'static LoopSyntax,
    pub place: Place<'source>,
    pub condition: Place<'source>,
    pub changes: Vec<Change<'source>>,
    pub ways_out: Vec<Place<'source>>,
    pub assertions: Vec<Place<'source>>,
    pub tries: Vec<Place<'source>>,
    pub followed: Vec<Followed<'source>>,
    inner_functions: Vec<Range<usize>>,
}

pub fn encloses(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    inner.start >= outer.start && inner.end <= outer.end
}

fn counts_up_by_itself(syntax: &LoopSyntax, names: &[&str], value: Option<Place>) -> bool {
    let Some(known) = value.filter(|_| names.len() == 1) else {
        return false;
    };
    let calls_something = known.within().any(|part| syntax.is_call(part) || syntax.is_await(part));
    !calls_something && matches!(known.kind(), "binary_expression" | "binary_operator") && syntax.names_read_in(known).any(|name| names.contains(&name))
}

fn signed_numeric_literal(text: &str) -> Option<f64> {
    let cleaned = text.trim().replace('_', "");
    (!cleaned.is_empty()).then(|| cleaned.parse::<f64>().ok()).flatten()
}

fn step_direction_of(place: Place, names: &[&str], value: Option<Place>) -> StepDirection {
    let text = place.text();
    if place.kind() == "update_expression" {
        if text.contains("++") {
            return StepDirection::Up;
        }
        if text.contains("--") {
            return StepDirection::Down;
        }
        return StepDirection::Unknown;
    }
    let operator = place.operator().unwrap_or_default();
    if matches!(operator, "+=" | "-=") {
        let Some(delta) = value.and_then(|rhs| signed_numeric_literal(rhs.text())).filter(|number| *number != 0.0) else {
            return StepDirection::Unknown;
        };
        let is_up = (operator == "+=") == (delta > 0.0);
        return if is_up { StepDirection::Up } else { StepDirection::Down };
    }
    let Some(binary) = value.filter(|known| matches!(known.kind(), "binary_expression" | "binary_operator")) else {
        return StepDirection::Unknown;
    };
    let named: Vec<Place> = binary.children().filter(|child| child.is_named()).collect();
    let other = (named.len() == 2).then(|| named.into_iter().find(|side| !names.contains(&side.text()))).flatten();
    let Some(delta) = other.and_then(|side| signed_numeric_literal(side.text())).filter(|number| *number != 0.0) else {
        return StepDirection::Unknown;
    };
    match binary.operator() {
        Some("+") => {
            if delta > 0.0 {
                StepDirection::Up
            } else {
                StepDirection::Down
            }
        }
        Some("-") => {
            if delta > 0.0 {
                StepDirection::Down
            } else {
                StepDirection::Up
            }
        }
        _ => StepDirection::Unknown,
    }
}

fn is_zero_step(place: Place<'_>, names: &[&str], value: Option<Place<'_>>) -> bool {
    let operator = place.operator().unwrap_or_default();
    if matches!(operator, "+=" | "-=") {
        return value.and_then(|rhs| signed_numeric_literal(rhs.text())).is_some_and(|number| number == 0.0);
    }
    let Some(binary) = value.filter(|known| matches!(known.kind(), "binary_expression" | "binary_operator")) else {
        return false;
    };
    if !matches!(binary.operator(), Some("+" | "-")) {
        return false;
    }
    let named: Vec<Place> = binary.children().filter(|child| child.is_named()).collect();
    let other = (named.len() == 2).then(|| named.into_iter().find(|side| !names.contains(&side.text()))).flatten();
    other.and_then(|side| signed_numeric_literal(side.text())).is_some_and(|number| number == 0.0)
}

pub fn change_at<'source>(syntax: &LoopSyntax, place: Place<'source>) -> Option<Change<'source>> {
    let shape = syntax.changes.iter().find(|shape| shape.kind == place.kind())?;
    let target = place.field(shape.target)?;
    let value = place.field(shape.value);
    let names = syntax.targets_of(target);
    let is_zero = is_zero_step(place, &names, value);
    let is_step = !is_zero && (syntax.steps.contains(&place.kind()) || counts_up_by_itself(syntax, &names, value));
    let step_direction = if is_step { step_direction_of(place, &names, value) } else { StepDirection::Unknown };
    Some(Change { names, place, value, is_step, is_zero_step: is_zero, step_direction, is_guarded: false, is_on_every_pass: true, is_in_inner_loop: false, is_in_inner_function: false })
}

struct ReadScope {
    is_what_a_break_leaves: bool,
    is_guarded: bool,
    is_on_every_pass: bool,
    is_in_inner_loop: bool,
}

fn leave_ended(open_ends: &mut Vec<usize>, offset: usize) {
    while open_ends.pop_if(|end| *end <= offset).is_some() {}
}

impl<'source> LoopFacts<'source> {
    pub fn of(syntax: &'static LoopSyntax, place: Place<'source>, helpers: &Helpers<'source>) -> Option<Self> {
        let (condition, body) = (place.field("condition")?, place.field("body")?);
        let mut facts = Self {
            syntax,
            place,
            condition,
            changes: Vec::new(),
            ways_out: Vec::new(),
            assertions: Vec::new(),
            tries: Vec::new(),
            followed: helpers.followed_in(condition),
            inner_functions: Vec::new(),
        };
        let mut breakable_ends: Vec<usize> = Vec::new();
        let mut inner_loop_ends: Vec<usize> = Vec::new();
        let mut guard_ends: Vec<usize> = Vec::new();
        let mut try_stack: Vec<(usize, bool)> = Vec::new();
        let mut has_seen_continue = false;
        for part in body.within() {
            leave_ended(&mut guard_ends, part.start());
            leave_ended(&mut breakable_ends, part.start());
            leave_ended(&mut inner_loop_ends, part.start());
            while try_stack.pop_if(|(end, _)| *end <= part.start()).is_some() {}
            let is_loop = syntax.loops.contains(&part.kind());
            if is_loop || syntax.switches.contains(&part.kind()) {
                breakable_ends.push(part.range().end);
            }
            if is_loop {
                inner_loop_ends.push(part.range().end);
            }
            let is_inner_function = syntax.functions.contains(&part.kind()) && !facts.is_in_inner_function(part.start());
            if is_inner_function {
                facts.inner_functions.push(part.range());
            }
            if syntax.guards.contains(&part.kind()) {
                guard_ends.push(part.range().end);
            }
            if part.kind() == "try_statement" {
                try_stack.push((part.range().end, false));
            }
            let enters_try_handler = matches!(part.kind(), "catch_clause" | "except_clause" | "finally_clause" | "else_clause");
            if (enters_try_handler || syntax.is_await(part) || syntax.is_call(part))
                && !facts.is_in_inner_function(part.start())
                && let Some((_, had_fallible)) = try_stack.last_mut()
            {
                *had_fallible = true;
            }
            if matches!(part.kind(), "continue_statement" | "continue_expression") && breakable_ends.is_empty() && !facts.is_in_inner_function(part.start()) {
                has_seen_continue = true;
            }
            let is_guarded = !guard_ends.is_empty();
            let is_in_inner_loop = !inner_loop_ends.is_empty();
            let is_after_try_risk = try_stack.iter().any(|(_, had_fallible)| *had_fallible);
            let is_on_every_pass = !is_guarded && !is_in_inner_loop && !is_after_try_risk && !has_seen_continue;
            facts.read(part, ReadScope { is_what_a_break_leaves: breakable_ends.is_empty(), is_guarded, is_on_every_pass, is_in_inner_loop });
        }
        Some(facts)
    }

    pub fn condition_parts(&self) -> impl Iterator<Item = Place<'source>> {
        self.condition.within().filter(|part| !self.followed.iter().any(|call| call.names(*part)))
    }

    pub fn is_followed_call(&self, part: Place<'source>) -> bool {
        self.syntax.is_call(part) && part.field("function").is_some_and(|callee| self.followed.iter().any(|call| *call.callee() == callee.range()))
    }

    pub fn places_judged(&self) -> impl Iterator<Item = Place<'source>> {
        std::iter::once(self.condition).chain(self.followed.iter().map(|call| call.body))
    }

    pub fn texts_judged(&self) -> Vec<&'source str> {
        let mut read_from = 0;
        let mut texts: Vec<&str> = self.followed.iter().map(|call| call.body.text()).collect();
        for callee in self.followed.iter().map(Followed::callee) {
            let start = callee.start - self.condition.start();
            texts.push(&self.condition.text()[read_from..start]);
            read_from = callee.end - self.condition.start();
        }
        texts.push(&self.condition.text()[read_from..]);
        texts
    }

    fn read(&mut self, part: Place<'source>, scope: ReadScope) {
        let is_in_inner_function = self.is_in_inner_function(part.start());
        self.changes.extend(change_at(self.syntax, part).map(|change| Change {
            is_in_inner_function,
            is_guarded: scope.is_guarded,
            is_on_every_pass: scope.is_on_every_pass,
            is_in_inner_loop: scope.is_in_inner_loop,
            ..change
        }));
        if is_in_inner_function {
            return;
        }
        let is_labelled = part.children().any(|child| matches!(child.kind(), "statement_identifier" | "label"));
        let leaves = self.syntax.ways_out.contains(&part.kind()) && (part.kind() != self.syntax.break_kind || is_labelled || scope.is_what_a_break_leaves);
        if leaves || self.is_call_of(part, self.syntax.exit_calls) {
            self.ways_out.push(part);
        }
        if self.syntax.assertions.contains(&part.kind()) || self.is_call_of(part, self.syntax.assertions) {
            self.assertions.push(part);
        }
        if part.kind() == "try_statement" {
            self.tries.push(part);
        }
    }

    fn is_call_of(&self, part: Place, callees: &[&str]) -> bool {
        let callee = if part.kind() == "macro_invocation" { part.field("macro") } else { part.field("function").filter(|_| self.syntax.is_call(part)) };
        callee.is_some_and(|known| callees.contains(&known.text()))
    }

    pub fn is_in_inner_function(&self, offset: usize) -> bool {
        self.inner_functions.last().is_some_and(|last| offset < last.end) && {
            let started = self.inner_functions.partition_point(|range| range.start <= offset);
            started.checked_sub(1).is_some_and(|index| offset < self.inner_functions[index].end)
        }
    }

    pub fn guards_of(&self, place: Place<'source>, within: &Range<usize>) -> Vec<Place<'source>> {
        let ancestors = std::iter::successors(place.parent(), |ancestor| ancestor.parent()).take_while(|ancestor| encloses(within, &ancestor.range()));
        ancestors.filter(|ancestor| self.syntax.guards.contains(&ancestor.kind())).collect()
    }
}
