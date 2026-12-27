use super::lengths::is_fixed_length_with;
use crate::pattern::Pattern;
use crate::text::{ceil_boundary, floor_boundary};
use std::collections::HashSet;
use std::ops::Range;

const MAX_ARGUMENT_BYTES: usize = 600;
const MAX_LOOK_BACK_BYTES: usize = 1000;
const MAX_WORDS_BEFORE_BYTES: usize = 80;

static PROMISE_OPENING: Pattern = Pattern::new(r"\bnew\s+Promise(?:<[^()]{0,80}>)?$");
static EXECUTOR_RESOLVER: Pattern = Pattern::new(r"^\s*(?:async\s+)?(?:function\b\s*)?\(?\s*([\w$]+)");
static RESOLVE: Pattern = Pattern::new(r"^(?:[\w$]+\.)*resolve$");
static FUNCTION_KEYWORD: Pattern = Pattern::new(r"\bfunction\s+$");
static ZERO_DELAY: Pattern = Pattern::new(r"^[+-]?0+(?:\.0*)?(?:\s*\*\s*\d+(?:\.\d*)?)*$");
static TYPED_PARAMETER: Pattern = Pattern::new(r"^[\w$]+\??\s*:");

pub struct Arguments<'code> {
    pub parts: Vec<&'code str>,
    pub end: usize,
}

pub fn words_before(code: &str, start: usize) -> &str {
    &code[ceil_boundary(code, start.saturating_sub(MAX_WORDS_BEFORE_BYTES))..start]
}

pub fn text_after(code: &str, start: usize, max_bytes: usize) -> &str {
    &code[start..floor_boundary(code, start + max_bytes)]
}

pub fn first_argument_at(code: &str, start: usize) -> Option<&str> {
    let trimmed_offset = code[start..].bytes().position(|byte| !byte.is_ascii_whitespace()).map_or(code.len(), |offset| start + offset);
    let text = text_after(code, trimmed_offset, MAX_ARGUMENT_BYTES);
    let mut depth = 0_usize;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b',' | b')' if depth == 0 => return Some(text[..index].trim()),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

pub fn arguments_at(code: &str, start: usize) -> Option<Arguments<'_>> {
    let text = text_after(code, start, MAX_ARGUMENT_BYTES);
    let mut parts = Vec::new();
    let mut part_start = 0;
    let mut depth = 0_usize;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b',' if depth == 0 => {
                parts.push(text[part_start..index].trim());
                part_start = index + 1;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => {
                parts.push(text[part_start..index].trim());
                return Some(Arguments { parts, end: start + index + 1 });
            }
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn enclosing_resolver(code: &str, call_start: usize) -> Option<&str> {
    let first = ceil_boundary(code, call_start.saturating_sub(MAX_LOOK_BACK_BYTES));
    let mut depth = 0_usize;
    for (offset, byte) in code[first..call_start].bytes().enumerate().rev() {
        let position = first + offset;
        match byte {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
            b'(' if PROMISE_OPENING.matches(words_before(code, position)) => {
                let executor = text_after(code, position + 1, MAX_WORDS_BEFORE_BYTES);
                return EXECUTOR_RESOLVER.captures_in(executor).first().map(|found| found.group(1));
            }
            _ => {}
        }
    }
    None
}

fn is_computed_wait(code: &str, call: &Range<usize>, arguments: &Arguments, is_constant: &dyn Fn(&str) -> bool) -> bool {
    if code[call.clone()].contains("setInterval") {
        return false;
    }
    let callback = arguments.parts.first().copied().unwrap_or_default();
    let Some(length) = arguments.parts.get(1).copied().filter(|written| !["", "undefined"].contains(written)) else {
        return !callback.is_empty() && !callback.contains("=>") && !is_fixed_length_with(callback, is_constant);
    };
    if !ZERO_DELAY.matches(length) && is_fixed_length_with(length, is_constant) {
        return false;
    }
    RESOLVE.matches(callback) || enclosing_resolver(code, call.start).is_some_and(|resolver| callback == resolver || callback.contains(&format!("{resolver}(")))
}

fn is_declaration(code: &str, start: usize, arguments: &Arguments) -> bool {
    if FUNCTION_KEYWORD.matches(words_before(code, start)) {
        return true;
    }
    let first_argument = arguments.parts.first().copied().unwrap_or_default();
    match text_after(code, arguments.end, MAX_WORDS_BEFORE_BYTES).trim_start().bytes().next() {
        Some(b'{') => true,
        Some(b':') => first_argument.is_empty() || TYPED_PARAMETER.matches(first_argument),
        _ => false,
    }
}

pub fn is_refused_timer_with(code: &str, call: &Range<usize>, is_constant: &dyn Fn(&str) -> bool) -> bool {
    arguments_at(code, call.end).is_none_or(|arguments| !is_declaration(code, call.start, &arguments) && !is_computed_wait(code, call, &arguments, is_constant))
}

pub fn is_refused_timer(code: &str, call: &Range<usize>, constant_names: &HashSet<&str>) -> bool {
    is_refused_timer_with(code, call, &|name| constant_names.contains(name))
}
