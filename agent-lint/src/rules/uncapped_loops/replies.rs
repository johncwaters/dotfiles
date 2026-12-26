use super::facts::{Change, LoopFacts};
use super::syntax::LoopSyntax;
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use crate::text::ceil_boundary;
use std::collections::HashSet;

pub const MAX_PLACES_READ: usize = 1000;
const MAX_CALLEE_BYTES: usize = 80;
pub const HARMLESS_BUILTINS: [&str; 24] = [
    "len",
    "str",
    "int",
    "float",
    "bool",
    "dict",
    "list",
    "set",
    "tuple",
    "min",
    "max",
    "sum",
    "sorted",
    "abs",
    "print",
    "isinstance",
    "getattr",
    "hasattr",
    "repr",
    "range",
    "enumerate",
    "zip",
    "any",
    "all",
];
const SPREADS: [&str; 3] = ["spread_element", "list_splat", "dictionary_splat"];
const ARGUMENT_LISTS: [&str; 2] = ["arguments", "argument_list"];
const JOINING_OPERATORS: [&str; 2] = ["+", "|"];
static DRAINING_CALL: Pattern = Pattern::new(concat!(
    r"(?i)^(?:pop(?:left|item|_front|_back)?|b?[lr]pop(?:lpush)?|shift|splice|dequeue|drain|claim|take|(?:try_?)?next|(?:__)?anext(?:__)?|chunk",
    r"|read(?:_?exactly|_?until)?|(?:try_)?recv|receive|fetch_?(?:one|many|row)|get_nowait|continue|advance|exec|wait)",
    r"(?:(?<=read|recv|eive)\w{0,20}(?:frame|line|chunk|packet|message|record|byte))?_?(?:event|message|line|chunk|item|value|record|token|frame|packet|row|char|byte|node|job|task|entry|command|key|field|document|text|json|until)?s?$",
));
static QUEUE_WAIT: Pattern = Pattern::new(r"^\(\s*(?:(?:block|timeout)\s*=[^,()]*,?\s*)*\)$");
static FETCHING_CALL: Pattern = Pattern::new(r"(?i)(?:^|\.)_*(?:fetch|request|download)\w*$|(?:session|client|requests|https?|api)\.(?:get|post|request|execute|query|send|list)\w*$");
static RESHAPING_CALL: Pattern = Pattern::new(r"(?i)^_?(?:replace|assign|update|evolve)$");
static NEXT_PAGE_CALL: Pattern = Pattern::new(r"(?i)next_?page");

#[derive(Default)]
pub struct Replies<'source> {
    pub awaited: HashSet<&'source str>,
    pub changed: HashSet<&'source str>,
    pub is_fetched: bool,
    called: HashSet<&'source str>,
    parts_of_called: HashSet<&'source str>,
}

fn last_name(callee: Place<'_>) -> &str {
    let text = callee.text();
    text.rsplit(['.', ':']).next().unwrap_or(text)
}

pub fn callee_of(call: Place<'_>) -> Option<&str> {
    call.field("function").map(last_name)
}

pub fn is_draining(call: Place) -> bool {
    let waits_on_a_queue = |callee: &str| callee == "get" && call.field("arguments").is_some_and(|arguments| QUEUE_WAIT.matches(arguments.text()));
    callee_of(call).is_some_and(|callee| DRAINING_CALL.matches(callee) || waits_on_a_queue(callee))
}

pub fn is_drained(syntax: &LoopSyntax, awaited: Place) -> bool {
    awaited.within().find(|part| syntax.is_call(*part)).is_some_and(is_draining)
}

pub fn parts_outside_drains<'source>(syntax: &LoopSyntax, value: Option<Place<'source>>) -> impl Iterator<Item = Place<'source>> {
    let mut drained_until = 0;
    value.into_iter().flat_map(Place::within).take(MAX_PLACES_READ).filter(move |part| {
        let is_drained_inside = part.start() < drained_until;
        if !is_drained_inside && syntax.is_call(*part) && is_draining(*part) {
            drained_until = part.range().end;
        }
        !is_drained_inside
    })
}

pub fn is_fetched(syntax: &LoopSyntax, part: Place) -> bool {
    syntax.is_call(part) && !is_draining(part) && part.field("function").is_some_and(is_fetching)
}

fn is_fetching(callee: Place) -> bool {
    let text = callee.text();
    FETCHING_CALL.matches(&text[ceil_boundary(text, text.len().saturating_sub(MAX_CALLEE_BYTES))..])
}

fn joins_more(own: Place, value: Place, syntax: &LoopSyntax) -> bool {
    let Some(holder) = own.parent().filter(|_| own.id() != value.id()) else {
        return false;
    };
    if SPREADS.contains(&holder.kind()) {
        return holder.parent().is_none_or(|list| !ARGUMENT_LISTS.contains(&list.kind()));
    }
    if ARGUMENT_LISTS.contains(&holder.kind()) {
        let is_the_whole_value = holder.parent().is_some_and(|call| call.id() == value.id() && callee_of(call).is_none_or(|callee| !RESHAPING_CALL.matches(callee)));
        return is_the_whole_value && holder.children().filter(|child| child.is_named()).count() > 1;
    }
    let is_joined_to = || holder.children().any(|child| JOINING_OPERATORS.contains(&child.text()));
    syntax.is_member(holder) && last_name(holder) == "concat" || !syntax.is_member(holder) && is_joined_to()
}

pub fn grows_itself(syntax: &LoopSyntax, change: &Change) -> bool {
    let Some(value) = change.value else {
        return false;
    };
    value.within().take(MAX_PLACES_READ).any(|part| syntax.is_name_or_path_read(part) && change.names.contains(&part.text()) && joins_more(part, value, syntax))
}

impl<'source> Replies<'source> {
    pub fn read_in(facts: &LoopFacts<'source>, condition_names: &HashSet<&'source str>) -> Self {
        let run_by_the_loop = || facts.changes.iter().filter(|change| !change.is_in_inner_function);
        let mut replies = Self { changed: run_by_the_loop().flat_map(|change| change.names.iter().copied()).chain(condition_names.iter().copied()).collect(), ..Self::default() };
        let replacing: Vec<&Change> = run_by_the_loop().filter(|change| !change.is_step && !grows_itself(facts.syntax, change)).collect();
        for change in replacing.iter().chain(&replacing) {
            replies.learn(facts.syntax, change);
        }
        replies
    }

    pub fn is_asked_by(&self, syntax: &LoopSyntax, call: Place) -> bool {
        let Some(callee) = call.field("function").filter(|_| syntax.is_call(call) && !is_draining(call)) else {
            return false;
        };
        let reads_a_changed_name = |place: Place| place.within().take(MAX_PLACES_READ).any(|part| syntax.is_name_or_path_read(part) && self.changed.contains(part.text()));
        call.field("arguments").is_some_and(reads_a_changed_name) || NEXT_PAGE_CALL.matches(last_name(callee)) && reads_a_changed_name(callee)
    }

    fn learn(&mut self, syntax: &LoopSyntax, change: &Change<'source>) {
        for part in parts_outside_drains(syntax, change.value) {
            let is_read = syntax.is_name_or_path_read(part);
            if syntax.is_await(part) && !is_drained(syntax, part) || is_read && self.awaited.contains(part.text()) {
                self.awaited.extend(&change.names);
            }
            if self.is_asked_by(syntax, part) {
                self.called.extend(&change.names);
                self.is_fetched |= part.field("function").is_some_and(is_fetching);
            }
            if is_read && !change.names.contains(&part.text()) && self.is_part_of_called(part.text()) {
                self.parts_of_called.extend(&change.names);
            }
        }
    }

    pub fn is_part_of_called(&self, name: &str) -> bool {
        self.called.contains(name) || self.parts_of_called.contains(name)
    }

    pub fn holds(&self, name: &str) -> bool {
        self.awaited.contains(name) || self.is_part_of_called(name)
    }
}
