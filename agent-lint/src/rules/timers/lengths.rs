use super::calls::{first_argument_at, words_before};
use super::scopes::ScopedBindings;
use crate::deadline;
use crate::pattern::{Found, Pattern};
use std::collections::HashSet;
use std::ops::Range;

static UNIT_WORDS: Pattern = Pattern::new(concat!(
    r"\b\w+\s*:(?!:)|\b(?:const|Duration)\b|\bInstant::now\(\)|\b(?:std|core|tokio|time)(?=\.|::)|(?<=::)(?:from_\w+|new\b)",
    r"|(?<=\.)(?:Second|(?:Milli|Micro|Nano)second|Minute|Hour)\b|\bTimeSpan\b|\bchrono\b|\b(?:float|int|U?Int(?:64)?)(?=\()",
    r"|(?<=\.)(?:now|From(?:Milliseconds|Microseconds|Seconds|Minutes|Hours|Days|Ticks)|of(?:Nanos|Millis|Seconds|Minutes|Hours|Days))\b",
    r"|(?:(?<=\.)|(?=\w+\())\b(?:(?:nano|micro|milli)?seconds|minutes|hours)\b",
));
static NAME: Pattern = Pattern::new(r"(?<![\w$])[A-Za-z_$][\w$]*");
static UPPERCASE_CONSTANT: Pattern = Pattern::new(r"^_*[A-Z][A-Z0-9_]*$");
static ZERO_LENGTH: Pattern = Pattern::new(r"^(?:0+(?:\.0*)?|[\w:.]*\bZERO)$");
static ZERO_DECIMAL: Pattern = Pattern::new(r"^[+-]?0+(?:_0+)*(?:\.0+(?:_0+)*)?(?:[ui](?:8|16|32|64|128|size)|f(?:32|64)|n)?$");
static ZERO_CALL_PREFIX: Pattern = Pattern::new(r"^(?:(?:std|core|tokio|time)(?:\.|::))*(?:Duration::(?:from_\w+|new)|TimeSpan\.From\w+|timedelta|float|int|U?Int(?:64)?|Duration)$");
static UNFINISHED_LENGTH: Pattern = Pattern::new(r"[-+*/%,.(\[{|&<>=?:\\]$");
static NUMERIC_CONSTANT: Pattern = Pattern::new(r"\b(?:const|final)\s+(?:[\w.]+\s+)?(\w+)(?:\s*:\s*\w*)?\s*=\s*([^;\n]{1,120})");
static GDSCRIPT_VAR_NAME: Pattern = Pattern::new(r"^var\s+(\w+)\b");
static GDSCRIPT_VAR_CONSTANT: Pattern = Pattern::new(r"^var\s+(\w+)(?:\s*:\s*[\w.]*)?\s*=\s*([^;\n]{1,120})");
static GDSCRIPT_FOR_VAR: Pattern = Pattern::new(r"^for\s+(\w+)\s+in\b");
static GDSCRIPT_FUNC: Pattern = Pattern::new(r"^(?:static\s+)?func\s+\w+\s*\(([^()]{0,400})\)");
static GDSCRIPT_ASSIGNMENT_LHS: Pattern = Pattern::new(r"(?:^|[ \t:;])(?:self\.)?(\w+)[ \t]*(?:(?<![!=<>:])=|[-+*/%&|^]=|<<=|>>=)(?!=)");
static GO_CONSTANT_BLOCK: Pattern = Pattern::new(r"\bconst\s*\(([^()]{1,4000})\)");
static GO_BLOCK_CONSTANT: Pattern = Pattern::new(r"(?m)^[ \t]*(\w+)[ \t]*=[ \t]*([^\n]{1,120})$");
static CONST_ASSERTION: Pattern = Pattern::new(r"\bas\s+const\b");
static GO_DURATION_UNIT: Pattern = Pattern::new(r"\b[A-Za-z_]\w*\.(?:(?:Nano|Micro|Milli)second|Second|Minute|Hour)\b");
static PARAMETER_LIST: Pattern = Pattern::new(r"\(([^()]{0,400})\)(?=[^(){}=;\n]{0,80}(?:=>|\{|:[ \t]*\n))");
static WORD: Pattern = Pattern::new(r"\w+");
static AWAITED_DELAY: Pattern = Pattern::new(r"(?:\bawait\s|\breturn\s|=>|[\[,])\s*(?:\w+\.)?$");

fn strip_balanced_parens(text: &str) -> &str {
    let mut current = text.trim();
    while current.starts_with('(') && current.ends_with(')') && current.len() >= 2 {
        let inner = &current[1..current.len() - 1];
        let mut depth = 0_i32;
        let is_balanced = inner.bytes().all(|byte| {
            depth += i32::from(byte == b'(') - i32::from(byte == b')');
            depth >= 0
        });
        if !is_balanced || depth != 0 {
            break;
        }
        current = inner.trim();
    }
    current
}

fn is_zero_arg(arg: &str) -> bool {
    let trimmed = arg.trim();
    let value = trimmed
        .split_once('=')
        .or_else(|| trimmed.split_once(':'))
        .filter(|(label, _)| !label.is_empty() && label.trim().bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
        .map_or(trimmed, |(_, rhs)| rhs);
    let unwrapped = strip_balanced_parens(value);
    ZERO_DECIMAL.matches(unwrapped) || ZERO_LENGTH.matches(unwrapped)
}

fn is_zero_atom(text: &str) -> bool {
    let unwrapped = strip_balanced_parens(text);
    if ZERO_LENGTH.matches(unwrapped) || ZERO_DECIMAL.matches(unwrapped) {
        return true;
    }
    let Some((prefix, args_with_close)) = unwrapped.split_once('(') else {
        return false;
    };
    let Some(args) = args_with_close.strip_suffix(')') else {
        return false;
    };
    ZERO_CALL_PREFIX.matches(prefix.trim()) && !args.trim().is_empty() && args.split(',').all(is_zero_arg)
}

pub fn is_zero_length(length: &str) -> bool {
    let unwrapped = strip_balanced_parens(length);
    if is_zero_atom(unwrapped) {
        return true;
    }
    if unwrapped.contains('*') && !unwrapped.contains(['+', '-', '|', '^', '/']) {
        let mut has_zero = false;
        for factor in unwrapped.split('*') {
            if is_zero_atom(factor) {
                has_zero = true;
                continue;
            }
            if !has_go_duration_unit(factor.trim()) {
                return false;
            }
        }
        return has_zero;
    }
    false
}

pub fn is_fixed_length_with(length: &str, is_constant: &dyn Fn(&str) -> bool) -> bool {
    let without_units = UNIT_WORDS.removed_from(length);
    NAME.ranges_in(&without_units).into_iter().map(|range| &without_units[range]).all(|name| UPPERCASE_CONSTANT.matches(name) || is_constant(name))
}

pub fn is_fixed_length(length: &str, constant_names: &HashSet<&str>) -> bool {
    is_fixed_length_with(length, &|name| constant_names.contains(name))
}

fn has_go_duration_unit(length: &str) -> bool {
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

fn gdscript_lines(code: &str) -> Vec<(usize, &str)> {
    let mut offset = 0;
    code.split_inclusive('\n')
        .map(|line| {
            let start = offset;
            offset += line.len();
            (start, line.trim_end_matches(['\r', '\n']))
        })
        .collect()
}

fn gdscript_func_scopes<'code>(lines: &[(usize, &'code str)], end_offset: usize) -> Vec<(Range<usize>, &'code str)> {
    let mut scopes = Vec::new();
    for (index, &(start, line)) in lines.iter().enumerate() {
        if line.starts_with([' ', '\t']) {
            continue;
        }
        let Some(found) = GDSCRIPT_FUNC.captures_in(line).into_iter().next() else {
            continue;
        };
        let end = lines[index + 1..].iter().find(|(_, next)| !next.trim().is_empty() && !next.starts_with([' ', '\t', '#'])).map_or(end_offset, |(next_start, _)| *next_start);
        scopes.push((start..end.max(start + 1), found.group(1)));
    }
    scopes
}

fn is_gdscript_export_var_annotation(trimmed: &str) -> bool {
    trimmed.starts_with("@export") && !trimmed.starts_with("@export_group") && !trimmed.starts_with("@export_subgroup") && !trimmed.starts_with("@export_category")
}

fn strip_gdscript_annotations(trimmed: &str) -> (bool, &str) {
    let mut rest = trimmed;
    let mut has_export = false;
    while rest.starts_with('@') {
        let bytes = rest.as_bytes();
        let mut index = 1_usize;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_') {
            index += 1;
        }
        has_export |= is_gdscript_export_var_annotation(&rest[..index]);
        if bytes.get(index) == Some(&b'(') {
            let mut depth = 1_usize;
            index += 1;
            while index < bytes.len() && depth > 0 {
                depth += usize::from(bytes[index] == b'(');
                depth -= usize::from(bytes[index] == b')');
                index += 1;
            }
        }
        rest = rest[index..].trim_start();
    }
    (has_export, rest)
}

fn gdscript_scope_at(line: &str, line_start: usize, func_scopes: &[(Range<usize>, &str)], file_scope: &Range<usize>) -> Range<usize> {
    if !line.starts_with([' ', '\t']) {
        return file_scope.clone();
    }
    func_scopes
        .partition_point(|(range, _)| range.start <= line_start)
        .checked_sub(1)
        .and_then(|index| func_scopes.get(index))
        .filter(|(range, _)| range.contains(&line_start))
        .map_or_else(|| file_scope.clone(), |(range, _)| range.clone())
}

pub(super) fn gdscript_bindings_in(code: &str) -> ScopedBindings {
    let mut bindings = ScopedBindings::from_file_constants(code);
    let file_scope = 0..code.len().max(1);
    let lines = gdscript_lines(code);
    let func_scopes = gdscript_func_scopes(&lines, file_scope.end);
    for (scope, params) in &func_scopes {
        for word in WORD.ranges_in(params) {
            bindings.push(scope.clone(), params[word].to_owned(), false);
        }
    }
    let mut invalidations = Vec::new();
    let mut has_pending_export = false;
    for (line_index, &(line_start, line)) in lines.iter().enumerate() {
        if line_index & 1023 == 0 && deadline::is_expired() {
            return ScopedBindings::default();
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (has_line_export, body) = strip_gdscript_annotations(trimmed);
        if body.is_empty() {
            has_pending_export |= has_line_export;
            continue;
        }
        let was_exported = std::mem::take(&mut has_pending_export) || has_line_export;
        let scope = gdscript_scope_at(line, line_start, &func_scopes, &file_scope);
        if let Some(declaration) = GDSCRIPT_VAR_NAME.captures_in(body).into_iter().next() {
            let is_const = !was_exported && GDSCRIPT_VAR_CONSTANT.captures_in(body).into_iter().next().is_some_and(|found| is_numeric(found.group(2)) && !is_zero_length(found.group(2)));
            bindings.push(scope, declaration.group(1).to_owned(), is_const);
            continue;
        }
        if let Some(loop_var) = GDSCRIPT_FOR_VAR.captures_in(body).into_iter().next() {
            bindings.push(scope, loop_var.group(1).to_owned(), false);
            continue;
        }
        if !body.starts_with("const ") && !body.starts_with("func ") && !body.starts_with("static func ") {
            for found in GDSCRIPT_ASSIGNMENT_LHS.captures_in(body) {
                invalidations.push((found.group(1).to_owned(), line_start + found.range.start));
            }
        }
    }
    for (name, offset) in invalidations {
        bindings.invalidate_innermost(&name, offset);
    }
    bindings
}

fn opens_a_statement(code: &str, start: usize) -> bool {
    let before = words_before(code, start).trim_end_matches([' ', '\t']);
    before.is_empty() || before.ends_with(['\n', '{', ';'])
}

pub fn is_unawaited_delay(code: &str, call: &Found) -> bool {
    &code[call.range.clone()] == "delay(" && !AWAITED_DELAY.matches(words_before(code, call.range.start))
}

pub fn is_constant_sleep_with(code: &str, call: &Found, is_constant: &dyn Fn(&str) -> bool) -> bool {
    if code[call.range.clone()].starts_with("<-") && !opens_a_statement(code, call.range.start) {
        return false;
    }
    let bare_length = call.group(1).trim();
    let length = if bare_length.is_empty() { first_argument_at(code, call.range.end).unwrap_or_default() } else { bare_length };
    !length.is_empty() && !UNFINISHED_LENGTH.matches(length) && !is_zero_length(length) && is_fixed_length_with(length, is_constant)
}
