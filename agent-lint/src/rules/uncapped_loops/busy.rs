use super::bounds::Bounds;
use super::facts::{Change, LoopFacts, change_at, encloses};
use super::replies::{HARMLESS_BUILTINS, MAX_PLACES_READ, Replies, callee_of, is_draining};
use super::syntax::LoopSyntax;
use crate::pattern::Pattern;
use crate::source::syntax::Place;
use std::collections::HashSet;

static BUSY_STATUS: Pattern = Pattern::new(r"(?i)(?:too_?many_?requests|service_?unavailable|http_?(?:429|503)\w*|status_?(?:ok|pending|retrying|failed|error))$");
static BUSY_REPLY: Pattern = Pattern::new(concat!(
    r"(?i)(?:status\w*|\.code|\bexit_?code|\breturn_?code)\s*(?:={2,3}|!={1,2}|>=|>|<=|<|\bin\b)\s*[\[({]?\s*(?:[\w.]+\s*,\s*)*(?:(?:429|503|500|502|504|400|200|0)\b|[\w.]*(?:too_?many_?requests|service_?unavailable|http_?(?:429|503)))",
    r"|\b(?:429|503|500|200|[\w.]*(?:too_?many_?requests|service_?unavailable))\s*(?:={2,3}|!={1,2}|<=|<)\s*[\w.]*(?:status|\.code)",
    r"|(?i)(?:!|\bnot\s+)[\w.]+\.ok\b|\b[\w.]+\.(?:is_err|isErr)\s*\(\s*\)",
    r#"|(?i)(?:status\w*|state)\s*(?:={2,3}|!={1,2}|\bin\b)\s*[\[({]?\s*["'](?:pending|retrying|running|queued|waiting|in_progress|failed|error|busy|ready|done|completed|succeeded|ok)["']"#,
));
static REPLY_NAMES_THE_WAIT: Pattern = Pattern::new(r#"(?i)[\w\])]\.retry_?after\b|["']retry-after["']"#);
static MAY_GIVE_UP: Pattern = Pattern::new(r"(?i)attempt|retries|budget|deadline|quota|or_?raise|or_?throw|(?:^|\.)(?:raise|throw|check|ensure|require|assert)_?");

pub struct BusyReply<'source> {
    asked_names: HashSet<&'source str>,
}

pub fn names_a_busy_status(path: &str) -> bool {
    BUSY_STATUS.matches(path)
}

fn is_given_itself(call: Place, change: &Change) -> bool {
    call.field("arguments").is_some_and(|arguments| arguments.children().any(|argument| change.names.contains(&argument.text())))
}

fn asks_again(syntax: &LoopSyntax, part: Place, change: &Change) -> bool {
    let is_asking = |callee: &str| !HARMLESS_BUILTINS.contains(&callee);
    syntax.is_call(part) && !is_draining(part) && callee_of(part).is_some_and(is_asking) && !is_given_itself(part, change)
}

fn may_give_up(facts: &LoopFacts) -> bool {
    let calls = facts.place.within().take(MAX_PLACES_READ).filter(|part| facts.syntax.is_call(*part));
    calls.filter_map(|call| call.field("function")).any(|callee| MAY_GIVE_UP.matches(callee.text()))
}

impl<'source> BusyReply<'source> {
    pub fn awaited_in(facts: &LoopFacts<'source>) -> Option<Self> {
        let says_busy = facts.texts_judged().iter().any(|text| BUSY_REPLY.matches(text)) || REPLY_NAMES_THE_WAIT.matches(facts.place.text());
        if !says_busy || may_give_up(facts) {
            return None;
        }
        let asks = |change: &&Change<'source>| change.value.into_iter().flat_map(Place::within).take(MAX_PLACES_READ).any(|part| asks_again(facts.syntax, part, change));
        let asking = facts.changes.iter().filter(|change| !change.is_step && !change.is_in_inner_function).filter(asks);
        Some(Self { asked_names: asking.flat_map(|change| change.names.iter().copied()).collect() })
    }

    pub fn is_asked_for_by(&self, syntax: &LoopSyntax, part: Place<'source>, change: &Change<'source>) -> bool {
        let copies_the_reply = || syntax.is_name_read(part) && self.asked_names.contains(part.text()) && !change.names.contains(&part.text());
        asks_again(syntax, part, change) || copies_the_reply()
    }
}

pub fn asks_again_in_its_condition(facts: &LoopFacts) -> bool {
    let syntax = facts.syntax;
    if !BUSY_REPLY.matches(facts.condition.text()) || may_give_up(facts) {
        return false;
    }
    let Some(change) = facts.condition.within().take(MAX_PLACES_READ).find_map(|part| change_at(syntax, part)) else {
        return false;
    };
    let reads_something_else = facts.condition.within().take(MAX_PLACES_READ).any(|part| {
        let is_constant = || part.text().starts_with(|letter: char| letter.is_uppercase()) || part.parent().is_some_and(|holder| names_a_busy_status(holder.text()));
        syntax.is_name_read(part) && !encloses(&change.place.range(), &part.range()) && !is_constant()
    });
    let asks = change.value.is_some_and(|value| value.within().take(MAX_PLACES_READ).any(|part| asks_again(syntax, part, &change)));
    asks && !reads_something_else && !Bounds::of(facts, Replies::default()).end_the_loop()
}
