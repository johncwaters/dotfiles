use super::bounds::{Bounds, EMPTY_VALUES, INSPECTING_CALLS};
use super::facts::{Change, LoopFacts};
use super::replies::{MAX_PLACES_READ, Replies, callee_of, grows_itself, is_drained, parts_outside_drains};
use super::syntax::LoopSyntax;
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use std::collections::HashSet;

const WAITING_CALLS: [&str; 3] = ["is_none", "is_err", "is_empty"];
const NEGATIONS: [&str; 2] = ["!", "not"];
const EQUALITIES: [&str; 5] = ["===", "==", "is", "in", "not in"];
const UNEQUAL_OR_ORDERED: [&str; 7] = ["!==", "!=", "is not", "<", ">", "<=", ">="];
static AWAITED_PAGE: Pattern = Pattern::new(concat!(
    r"(?i)cursor|token|offset|marker|continu|after|has_?(?:more|next)|\bmore\b|_more\b|\bnext|_next|next_?(?:page|url|link|key|id)|(?:url|link)\b",
    r"|\bpage\b(?!\s*\.)|page_?(?:num|index|no\b|size)|last_?(?:evaluated_?)?key",
));
static FETCHED_PLACE: Pattern = Pattern::new(r"(?i)(?:url|uri|link|cursor|token|marker)$");
static STATE_NAME: Pattern = Pattern::new(r"\bis_(?!empty)[a-z]|\bis(?!Empty)[A-Z]");
static STATE_VALUE: Pattern = Pattern::new(r#"^(?:b?["'`].+["'`]|[tT]rue|[fF]alse|[2-9][\d_.]*|1[\d_.]+|(?:[\w$]+(?:\.|::))*[A-Z]\w*)$"#);
static CALLED_PAGE_PART: Pattern = Pattern::new(concat!(
    r#"(?i)^(?:\??\.|\[\s*["'](?:@odata\.)?)"#,
    r"(?:has_?(?:more|next_?page)\w*|(?:next|end|page|continuation|resumption)_?(?:cursor|page|token|url|uri|link|marker|key|offset)\w*|\w*cursor|is_?truncated|last_?evaluated_?key)",
    r#"(?:["']\s*\])?$|^\[\s*["'](?:next|after|more)["']\s*\]$"#,
));
static PAGE_KEY_READ: Pattern = Pattern::new(
    r#"(?i)^\(\s*["'](?:next|after|more|has_?(?:more|next_?page)\w*|(?:next|end|page|continuation)_?(?:cursor|page|token|url|uri|link|marker|key)\w*|\w*cursor|is_?truncated|last_?evaluated_?key)["']"#,
);
static MORE_PAGES_CALL: Pattern = Pattern::new(r"(?i)^has_?(?:next_?page|more\w*)$");
static REST_OF_A_LIST: Pattern = Pattern::new(r"\[[\w.+\- ]*:[\w.+\- ]*\]|\.(?:slice|splice|subarray|split_off|split_at)\(|\[[\w.+\- ]*\.\.[\w.+\- ]*\]");
static CONSTANT_NAME: Pattern = Pattern::new(r"^[A-Z]");

fn is_pattern_part(place: Place, condition: Place) -> bool {
    std::iter::successors(Some(place), |part| part.parent()).take_while(|part| part.start() >= condition.start() && part.id() != condition.id()).any(|part| part.is_field("pattern"))
}

fn paths_from<'source>(syntax: &LoopSyntax, root: Place<'source>) -> impl Iterator<Item = &'source str> {
    let holding = |known: &Place<'source>| known.parent().filter(|holder| syntax.is_path(*holder) && holder.start() == known.start());
    std::iter::successors(Some(root), holding).map(Place::text)
}

fn names_the_condition_reads<'source>(facts: &LoopFacts<'source>) -> Option<HashSet<&'source str>> {
    let syntax = facts.syntax;
    let changed_names: HashSet<&str> = facts.changes.iter().flat_map(|change| change.names.iter().copied()).collect();
    let mut names = HashSet::new();
    for part in facts.condition.within().take(MAX_PLACES_READ) {
        let is_inspecting = !syntax.is_call(part) || callee_of(part).is_some_and(|callee| INSPECTING_CALLS.contains(&callee) || MORE_PAGES_CALL.matches(callee));
        let is_change = part.kind() != "let_condition" && syntax.changes.iter().any(|shape| shape.kind == part.kind());
        if !is_inspecting || is_change || syntax.is_await(part) || part.kind() == "super" {
            return None;
        }
        let is_called = part.is_field("function") && part.parent().is_some_and(|parent| syntax.is_call(parent));
        let is_root = syntax.is_name_read(part) || matches!(part.kind(), "this" | "self") && part.is_named();
        if !is_root || is_called || CONSTANT_NAME.matches(part.text()) || is_pattern_part(part, facts.condition) {
            continue;
        }
        let known_count = names.len();
        names.extend(paths_from(syntax, part).filter(|path| changed_names.contains(path)));
        if names.len() == known_count {
            names.insert(part.text());
        }
    }
    (!names.is_empty()).then_some(names)
}

fn waits_for_a_state(facts: &LoopFacts) -> bool {
    let syntax = facts.syntax;
    let compares_a_state = |part: Place| {
        let has_operator = |operators: &[&str]| part.children().any(|child| operators.contains(&child.text()));
        let has_state = || part.children().any(|side| STATE_VALUE.matches(side.text()));
        has_operator(&EQUALITIES) || has_operator(&UNEQUAL_OR_ORDERED) && has_state()
    };
    let is_negated = |part: Place| part.first_child().is_some_and(|operator| NEGATIONS.contains(&operator.text()));
    let mut parts = facts.condition.within().take(MAX_PLACES_READ);
    parts.any(|part| {
        syntax.not_operators.contains(&part.kind()) && is_negated(part)
            || syntax.comparisons.contains(&part.kind()) && compares_a_state(part)
            || syntax.is_call(part) && callee_of(part).is_some_and(|callee| WAITING_CALLS.contains(&callee))
    })
}

struct Condition<'facts, 'source> {
    changes: Vec<&'facts Change<'source>>,
    does_read_a_part: bool,
    awaits_a_page: bool,
    calls_for_a_page: bool,
}

impl<'facts, 'source> Condition<'facts, 'source> {
    fn of(facts: &'facts LoopFacts<'source>, names: &HashSet<&'source str>, replies: &Replies<'source>) -> Self {
        let syntax = facts.syntax;
        let changes: Vec<&Change> = facts.changes.iter().filter(|change| change.names.iter().any(|name| names.contains(name))).collect();
        let values = || changes.iter().filter_map(|change| change.value);
        let read_places = || std::iter::once(facts.condition).chain(values());
        let names_a_page = |part: Place| {
            let key_read = || part.field("arguments").filter(|_| syntax.is_call(part) && callee_of(part) == Some("get"));
            let is_page_member = || part.first_child().is_some_and(|object| CALLED_PAGE_PART.matches(&part.text()[object.range().len()..])) && !replies.changed.contains(part.text());
            syntax.is_member(part) && is_page_member() || key_read().is_some_and(|arguments| PAGE_KEY_READ.matches(arguments.text()))
        };
        Self {
            does_read_a_part: facts.condition.within().take(MAX_PLACES_READ).any(|part| syntax.is_member(part)),
            awaits_a_page: read_places().any(|place| AWAITED_PAGE.matches(place.text())) || STATE_NAME.matches(facts.condition.text()) || waits_for_a_state(facts),
            calls_for_a_page: replies.is_fetched && names.iter().any(|name| FETCHED_PLACE.matches(name)) || read_places().flat_map(|place| place.within().take(MAX_PLACES_READ)).any(names_a_page),
            changes,
        }
    }

    fn is_set_by_a_reply(&self, change: &Change<'source>, bounds: &Bounds<'_, 'source>) -> bool {
        let Some(value) = change.value.filter(|_| !change.is_step && !change.is_in_inner_function) else {
            return false;
        };
        if EMPTY_VALUES.contains(&value.text()) {
            return true;
        }
        if grows_itself(bounds.facts.syntax, change) || bounds.is_capped_in(value) || REST_OF_A_LIST.matches(value.text()) {
            return false;
        }
        let (syntax, replies) = (bounds.facts.syntax, &bounds.replies);
        let parts = || parts_outside_drains(syntax, Some(value));
        let is_awaited = || parts().any(|part| syntax.is_await(part) && !is_drained(syntax, part) || syntax.is_name_or_path_read(part) && replies.awaited.contains(part.text()));
        let is_part_of_a_reply = || parts().any(|part| syntax.is_name_or_path_read(part) && replies.is_part_of_called(part.text()));
        let is_asked_again = || self.does_read_a_part && parts().any(|part| replies.is_asked_by(syntax, part));
        self.awaits_a_page && is_awaited() || self.calls_for_a_page && (is_part_of_a_reply() || is_asked_again())
    }
}

pub fn ends_only_by_a_reply(facts: &LoopFacts) -> bool {
    let Some(names) = names_the_condition_reads(facts) else {
        return false;
    };
    let replies = Replies::read_in(facts, &names);
    let condition = Condition::of(facts, &names, &replies);
    if !condition.awaits_a_page && !condition.calls_for_a_page {
        return false;
    }
    let bounds = Bounds::of(facts, replies);
    let is_emptied = |change: &Change| change.value.is_some_and(|value| EMPTY_VALUES.contains(&value.text()));
    let replied_names: HashSet<&str> = condition.changes.iter().filter(|change| !is_emptied(change)).flat_map(|change| change.names.iter().copied()).collect();
    names.is_subset(&replied_names) && condition.changes.iter().all(|change| condition.is_set_by_a_reply(change, &bounds)) && !bounds.end_the_loop()
}
