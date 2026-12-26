use super::helpers::{Followed, Helpers};
use super::syntax::LoopSyntax;
use crate::source::syntax::Place;
use std::ops::Range;

pub struct Change<'source> {
    pub names: Vec<&'source str>,
    pub place: Place<'source>,
    pub value: Option<Place<'source>>,
    pub is_step: bool,
    pub is_guarded: bool,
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

pub fn change_at<'source>(syntax: &LoopSyntax, place: Place<'source>) -> Option<Change<'source>> {
    let shape = syntax.changes.iter().find(|shape| shape.kind == place.kind())?;
    let target = place.field(shape.target)?;
    let value = place.field(shape.value);
    let names = syntax.targets_of(target);
    let is_step = syntax.steps.contains(&place.kind()) || counts_up_by_itself(syntax, &names, value);
    Some(Change { names, place, value, is_step, is_guarded: false, is_in_inner_function: false })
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
        let mut guard_ends: Vec<usize> = Vec::new();
        for part in body.within() {
            leave_ended(&mut guard_ends, part.start());
            leave_ended(&mut breakable_ends, part.start());
            if syntax.loops.contains(&part.kind()) || syntax.switches.contains(&part.kind()) {
                breakable_ends.push(part.range().end);
            }
            let is_inner_function = syntax.functions.contains(&part.kind()) && !facts.is_in_inner_function(part.start());
            if is_inner_function {
                facts.inner_functions.push(part.range());
            }
            if syntax.guards.contains(&part.kind()) {
                guard_ends.push(part.range().end);
            }
            facts.read(part, breakable_ends.is_empty(), !guard_ends.is_empty());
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

    fn read(&mut self, part: Place<'source>, is_what_a_break_leaves: bool, is_guarded: bool) {
        let is_in_inner_function = self.is_in_inner_function(part.start());
        self.changes.extend(change_at(self.syntax, part).map(|change| Change { is_in_inner_function, is_guarded, ..change }));
        if is_in_inner_function {
            return;
        }
        let is_labelled = part.children().any(|child| matches!(child.kind(), "statement_identifier" | "label"));
        let leaves = self.syntax.ways_out.contains(&part.kind()) && (part.kind() != self.syntax.break_kind || is_labelled || is_what_a_break_leaves);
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
