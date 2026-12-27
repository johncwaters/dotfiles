use super::calls::{first_argument_at, words_before};
use crate::language::Language;
use crate::pattern::{Found, Pattern};
use std::collections::HashSet;

static UNIT_WORDS: Pattern = Pattern::new(concat!(
    r"\b\w+\s*:(?!:)|\b(?:const|Duration)\b|\bInstant::now\(\)|\b(?:std|core|tokio|time)(?=\.|::)|(?<=::)(?:from_\w+|new\b)",
    r"|(?<=\.)(?:Second|(?:Milli|Micro|Nano)second|Minute|Hour)\b|\bTimeSpan\b|\bchrono\b|\b(?:float|int|U?Int(?:64)?)(?=\()",
    r"|(?<=\.)(?:now|From(?:Milliseconds|Microseconds|Seconds|Minutes|Hours|Days|Ticks)|of(?:Nanos|Millis|Seconds|Minutes|Hours|Days))\b",
    r"|(?:(?<=\.)|(?=\w+\())\b(?:(?:nano|micro|milli)?seconds|minutes|hours)\b",
));
static NAME: Pattern = Pattern::new(r"(?<![\w$])[A-Za-z_$][\w$]*");
static UPPERCASE_CONSTANT: Pattern = Pattern::new(r"^_*[A-Z][A-Z0-9_]*$");
static ZERO_LENGTH: Pattern = Pattern::new(r"^(?:0+(?:\.0*)?|[\w:.]*\bZERO)$");
static UNFINISHED_LENGTH: Pattern = Pattern::new(r"[-+*/%,.(\[{|&<>=?:\\]$");
static NUMERIC_CONSTANT: Pattern = Pattern::new(r"\b(?:const|final)\s+(?:[\w.]+\s+)?(\w+)(?:\s*:\s*\w*)?\s*=\s*([^;\n]{1,120})");
static GDSCRIPT_VAR_CONSTANT: Pattern = Pattern::new(r"(?m)^[ \t]*var\s+(\w+)(?:\s*:\s*\w*)?\s*=\s*([^;\n]{1,120})");
static ASSIGNMENT_LHS: Pattern = Pattern::new(r"(?m)^[ \t]*(\w+)[ \t]*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
static GO_CONSTANT_BLOCK: Pattern = Pattern::new(r"\bconst\s*\(([^()]{1,4000})\)");
static GO_BLOCK_CONSTANT: Pattern = Pattern::new(r"(?m)^[ \t]*(\w+)[ \t]*=[ \t]*([^\n]{1,120})$");
static CONST_ASSERTION: Pattern = Pattern::new(r"\bas\s+const\b");
static GO_DURATION_UNIT: Pattern = Pattern::new(r"\b[A-Za-z_]\w*\.(?:(?:Nano|Micro|Milli)second|Second|Minute|Hour)\b");
static PARAMETER_LIST: Pattern = Pattern::new(r"\(([^()]{0,400})\)(?=[^(){}=;\n]{0,80}(?:=>|\{|:[ \t]*\n))");
static WORD: Pattern = Pattern::new(r"\w+");
static AWAITED_DELAY: Pattern = Pattern::new(r"(?:\bawait\s|\breturn\s|=>|[\[,])\s*(?:\w+\.)?$");

pub fn is_fixed_length(length: &str, constant_names: &HashSet<&str>) -> bool {
    let without_units = UNIT_WORDS.removed_from(length);
    NAME.ranges_in(&without_units).into_iter().map(|range| &without_units[range]).all(|name| UPPERCASE_CONSTANT.matches(name) || constant_names.contains(name))
}

pub fn has_go_duration_unit(length: &str) -> bool {
    GO_DURATION_UNIT.matches(length)
}

pub fn has_duration_literal(length: &str) -> bool {
    length.bytes().any(|byte| byte.is_ascii_digit()) || has_go_duration_unit(length)
}

fn is_numeric(length: &str) -> bool {
    let no_constants = HashSet::new();
    length.bytes().any(|byte| byte.is_ascii_digit()) && is_fixed_length(&CONST_ASSERTION.removed_from(length), &no_constants)
}

pub fn constant_names_in(code: &str) -> HashSet<&str> {
    let blocks = GO_CONSTANT_BLOCK.captures_in(code).into_iter().flat_map(|block| GO_BLOCK_CONSTANT.captures_in(block.group(1)));
    let declarations = NUMERIC_CONSTANT.captures_in(code).into_iter().chain(blocks);
    let mut names: HashSet<&str> = declarations.filter(|declaration| is_numeric(declaration.group(2))).map(|declaration| declaration.group(1)).collect();
    if names.is_empty() {
        return names;
    }
    for parameters in PARAMETER_LIST.captures_in(code) {
        for word in WORD.ranges_in(parameters.group(1)) {
            names.remove(&parameters.group(1)[word]);
        }
    }
    names
}

pub fn constant_names_for(code: &str, language: Language) -> HashSet<&str> {
    let mut names = constant_names_in(code);
    if language != Language::GdScript {
        return names;
    }
    let mutated: HashSet<&str> = ASSIGNMENT_LHS.captures_in(code).into_iter().map(|found| found.group(1)).collect();
    for declaration in GDSCRIPT_VAR_CONSTANT.captures_in(code) {
        let name = declaration.group(1);
        if !mutated.contains(name) && is_numeric(declaration.group(2)) {
            names.insert(name);
        }
    }
    for parameters in PARAMETER_LIST.captures_in(code) {
        for word in WORD.ranges_in(parameters.group(1)) {
            names.remove(&parameters.group(1)[word]);
        }
    }
    names
}

fn opens_a_statement(code: &str, start: usize) -> bool {
    let before = words_before(code, start).trim_end_matches([' ', '\t']);
    before.is_empty() || before.ends_with(['\n', '{', ';'])
}

pub fn is_unawaited_delay(code: &str, call: &Found) -> bool {
    &code[call.range.clone()] == "delay(" && !AWAITED_DELAY.matches(words_before(code, call.range.start))
}

pub fn is_constant_sleep(code: &str, call: &Found, constant_names: &HashSet<&str>) -> bool {
    if code[call.range.clone()].starts_with("<-") && !opens_a_statement(code, call.range.start) {
        return false;
    }
    let bare_length = call.group(1).trim();
    let length = if bare_length.is_empty() { first_argument_at(code, call.range.end).unwrap_or_default() } else { bare_length };
    !length.is_empty() && !UNFINISHED_LENGTH.matches(length) && !ZERO_LENGTH.matches(length) && is_fixed_length(length, constant_names)
}
