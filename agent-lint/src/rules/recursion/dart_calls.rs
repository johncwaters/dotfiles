use crate::pattern::{Found, Pattern};
use crate::source::dart::{DartCode, is_name_byte, just_before};
use std::collections::HashSet;

static CALL: Pattern = Pattern::new(r"(?:(this|_*[A-Z][\w$]*)\.)?([a-z_$][\w$]*)(?:<[^()<>;]{0,200}>)?\(");
static PASSED_NAME: Pattern = Pattern::new(
    r"\.(?:any|every|expand|firstWhere|fold|forEach|lastWhere|map|reduce|removeWhere|retainWhere|singleWhere|skipWhile|sort|takeWhile|where)(?:<[^()]{0,200}>)?\(\s*(?:(this)\.)?([a-z_$][\w$]*)\s*[,)]",
);
static ITERATING_CALL: Pattern =
    Pattern::new(r"\.(?:any|every|expand|firstWhere|fold|forEach|lastWhere|map|reduce|removeWhere|retainWhere|singleWhere|skipWhile|sort|takeWhile|where)(?:<[^()]{0,200}>)?$");
static SPAWN_BEFORE: Pattern = Pattern::new(r"\bunawaited\(\s{0,80}$");

pub struct DartCall<'code> {
    pub start: usize,
    pub receiver: &'code str,
    pub name: &'code str,
    pub is_statement: bool,
}

pub fn is_iterating_call_before(code: &str, offset: usize) -> bool {
    ITERATING_CALL.matches(just_before(code, offset).trim_end())
}

fn starts_a_name(code: &str, offset: usize) -> bool {
    let before = &code[..offset];
    before.ends_with("...") || !before.bytes().next_back().is_some_and(|byte| is_name_byte(byte) || byte == b'.')
}

fn is_statement(dart: &DartCode, call: &Found) -> bool {
    let closing = dart.brackets.partner_of(call.range.end - 1);
    let is_ended = closing.is_some_and(|index| dart.code[index + 1..].trim_start().starts_with(';'));
    is_ended && dart.code[..call.range.start].trim_end().ends_with([';', '{', '}', ')'])
}

pub fn calls_in<'code>(dart: &DartCode<'code>, headers: &HashSet<usize>) -> Vec<DartCall<'code>> {
    let is_call = |found: &Found| starts_a_name(dart.code, found.range.start) && !headers.contains(&(found.range.end - 1));
    let direct = CALL.captures_in(dart.code).into_iter().filter(is_call).map(|found| (is_statement(dart, &found), found));
    let passed = PASSED_NAME.captures_in(dart.code).into_iter().map(|found| (false, found));
    let is_awaited = |start: usize| !SPAWN_BEFORE.matches(just_before(dart.code, start));
    let called = direct.chain(passed).map(|(is_statement, found)| DartCall { start: found.range.start, receiver: found.group(1), name: found.group(2), is_statement });
    let mut calls: Vec<DartCall> = called.filter(|call| is_awaited(call.start)).collect();
    calls.sort_by_key(|call| call.start);
    calls
}
