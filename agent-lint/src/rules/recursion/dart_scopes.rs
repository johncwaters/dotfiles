use super::dart_calls::is_iterating_call_before;
use crate::pattern::Pattern;
use crate::source::dart::{DartCode, DartFunction, just_before};
use crate::text::{first_word_of, words_in};
use std::collections::HashMap;
use std::ops::Range;

const LONGEST_TYPE_HEADER: usize = 2000;
const MAX_MATCHES_READ: usize = 4;

static TYPE_KEYWORD: Pattern = Pattern::new(r"\b(?:class|mixin|extension|enum)\s");
static TYPE_NAME: Pattern = Pattern::new(r"\b(?:class|mixin|extension|enum|type)\s+(?!class\b|type\b)([\w$]+)");
static CASE_START: Pattern = Pattern::new(r"^\s*(?:case|default)\b");
static SWITCH_HEAD: Pattern = Pattern::new(r"\bswitch\s{0,80}$");
static LOCAL_NAME: Pattern = Pattern::new(r"[\w$>?\]]\s+([a-z_$][\w$]*)\s*(?:=(?!=)|;|\bin\b)");
static PATTERN_NAME: Pattern = Pattern::new(r"\b(?:final|var)\s+(?:[\w$.]+(?:<[^()<>;]{0,200}>)?\??\s+)?([a-z_$][\w$]*)\s*[,)\]}]");
static DESTRUCTURED: Pattern = Pattern::new(r"\b(?:final|var)\s+[\w$.]*\s*[(\[{]([^;=]{0,300})[)\]}]\s*=(?!=)");
static LOWERCASE_NAME: Pattern = Pattern::new(r"[a-z_$][\w$]*");
static PARAMETER_NAME: Pattern = Pattern::new(r"([\w$]+)\s*(?:\([^()]*\)\s*\??\s*)?$");
static CALLABLE_NAME: Pattern = Pattern::new(r"^_*[a-z$][\w$]*$");

pub struct Scope<'code> {
    pub header_index: Option<usize>,
    pub range: Range<usize>,
    pub type_name: Option<&'code str>,
    pub callable_name: Option<&'code str>,
    pub parameter_names: Vec<&'code str>,
    pub first_await: Option<usize>,
    pub is_static: bool,
    pub is_passed_through: bool,
}

#[derive(Default)]
pub struct LocalNames<'code> {
    ranges_by_name: HashMap<&'code str, Vec<Range<usize>>>,
}

impl<'code> LocalNames<'code> {
    pub fn of(code: &'code str) -> Self {
        let bound = [&LOCAL_NAME, &PATTERN_NAME].into_iter().flat_map(|pattern| pattern.captures_in(code)).map(|found| (found.group(1), found.range));
        let destructured = DESTRUCTURED.captures_in(code).into_iter().flat_map(|found| {
            let names = found.group(1);
            LOWERCASE_NAME.ranges_in(names).into_iter().map(move |range| (&names[range], found.range.clone()))
        });
        let mut locals = Self::default();
        for (name, range) in bound.chain(destructured) {
            locals.ranges_by_name.entry(name).or_default().push(range);
        }
        locals.ranges_by_name.values_mut().for_each(|ranges| ranges.sort_unstable_by_key(|range| range.start));
        locals
    }

    pub fn bind_within(&self, name: &str, body: &Range<usize>) -> bool {
        let Some(ranges) = self.ranges_by_name.get(name) else {
            return false;
        };
        let first_inside = ranges.partition_point(|range| range.start < body.start);
        ranges[first_inside..].iter().take(MAX_MATCHES_READ).any(|range| range.end <= body.end)
    }
}

fn type_scopes_in<'code>(dart: &DartCode<'code>) -> Vec<Scope<'code>> {
    let mut read_until = 0;
    let mut scopes = Vec::new();
    for keyword in TYPE_KEYWORD.ranges_in(dart.code) {
        let ended = dart.code[keyword.end..].bytes().take(LONGEST_TYPE_HEADER).position(|byte| matches!(byte, b'{' | b'}' | b';'));
        let Some(open_index) = ended.map(|length| keyword.end + length).filter(|index| keyword.start >= read_until && dart.code.as_bytes()[*index] == b'{') else {
            continue;
        };
        read_until = open_index + 1;
        let named = TYPE_NAME.captures_in(&dart.code[keyword.start..open_index]).into_iter().next();
        scopes.push(Scope {
            header_index: None,
            range: open_index..dart.brackets.partner_of(open_index).unwrap_or(dart.code.len()),
            type_name: Some(named.map_or("", |found| found.group(1))),
            callable_name: None,
            parameter_names: Vec::new(),
            first_await: None,
            is_static: false,
            is_passed_through: false,
        });
    }
    scopes
}

fn is_switch_arm(dart: &DartCode, function: &DartFunction) -> bool {
    let holder = dart.brackets.enclosing(function.open_index).filter(|index| !function.is_block && dart.code.as_bytes()[*index] == b'{');
    let Some(switch_index) = holder else {
        return false;
    };
    let subject = dart.code[..switch_index].trim_end();
    let subject_start = subject.len().checked_sub(1).filter(|_| subject.ends_with(')')).and_then(|index| dart.brackets.partner_of(index));
    subject_start.is_some_and(|start| SWITCH_HEAD.matches(just_before(dart.code, start))) && !CASE_START.matches(&dart.code[switch_index + 1..])
}

fn parameter_name<'code>(code: &'code str, range: &Range<usize>) -> Option<&'code str> {
    let declared = code[range.clone()].split('=').next().unwrap_or_default().trim_end();
    PARAMETER_NAME.captures_in(declared).pop().map(|found| found.group(1))
}

fn first_await_in(code: &str, function: &DartFunction, awaits: &[usize]) -> Option<usize> {
    let header_tail = code.get(function.header_end..function.body.start)?;
    let next = awaits.get(awaits.partition_point(|offset| *offset < function.body.start)).copied();
    next.filter(|offset| *offset < function.body.end && words_in(header_tail, "async").next().is_some())
}

fn is_static(code: &str, function: &DartFunction) -> bool {
    let declaration = just_before(code, function.open_index).rsplit([';', '{', '}']).next().unwrap_or_default();
    words_in(declaration, "static").next().is_some()
}

pub fn scopes_in<'code>(dart: &DartCode<'code>) -> Vec<Scope<'code>> {
    let awaits: Vec<usize> = words_in(dart.code, "await").collect();
    let functions = dart.functions.iter().filter(|function| !is_switch_arm(dart, function)).map(|function| Scope {
        header_index: Some(function.open_index),
        range: function.body.clone(),
        type_name: None,
        callable_name: Some(function.name).filter(|name| CALLABLE_NAME.matches(name)),
        parameter_names: function.parameters.iter().filter_map(|range| parameter_name(dart.code, range)).collect(),
        first_await: first_await_in(dart.code, function, &awaits),
        is_static: is_static(dart.code, function),
        is_passed_through: function.name.is_empty()
            && dart.brackets.enclosing(function.open_index).is_some_and(|index| dart.code.as_bytes()[index] == b'(' && is_iterating_call_before(dart.code, index)),
    });
    let mut scopes: Vec<Scope> = type_scopes_in(dart).into_iter().chain(functions).collect();
    scopes.sort_by_key(|scope| (scope.range.start, std::cmp::Reverse(scope.range.end)));
    scopes
}

pub fn is_type_named(scope: &Scope, receiver: &str) -> bool {
    scope.type_name.is_some_and(|name| receiver == "this" || first_word_of(name) == receiver)
}
