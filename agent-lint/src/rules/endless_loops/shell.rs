use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use std::collections::{HashMap, HashSet};

static SHELL_CONST_TRUE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:readonly|local|export)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=(true|:|1)(?=[ \t;#\n]|$)");
static SHELL_ASSIGN_ANY: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:readonly|local|export)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=");
static SHELL_WHILE_VAR: Pattern = Pattern::new(r"(?<![\w-])while[ \t]+(?:\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?|\[\s*\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?\s*=\s*(?:true|1)\s*\])");
static SHELL_TEST: Pattern = Pattern::new(r"(?<![\w-])while[ \t]+(\[\[?)[ \t]+([^\n;&|]+?)[ \t]+(\]\]?)");
static SHELL_ARITH_HEAD: Pattern = Pattern::new(r"(?<![\w-])(while|until|for)\s*\(\(");

fn has_balanced_parens(text: &str) -> bool {
    let mut depth = 0_i32;
    for byte in text.bytes() {
        depth += i32::from(byte == b'(') - i32::from(byte == b')');
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn strip_outer_parens(raw: &str) -> &str {
    let mut current = raw.trim();
    for _ in 0..8 {
        let Some(inner) = current.strip_prefix('(').and_then(|tail| tail.strip_suffix(')')) else {
            break;
        };
        if !has_balanced_parens(inner) {
            break;
        }
        current = inner.trim();
    }
    current
}

fn parse_unsigned_shell_int(current: &str) -> Option<i128> {
    if let Some(hex) = current.strip_prefix("0x").or_else(|| current.strip_prefix("0X")) {
        return (!hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| i128::from_str_radix(hex, 16).ok()).flatten();
    }
    if current.starts_with('0') && current.len() > 1 {
        return current.bytes().all(|byte| (b'0'..=b'7').contains(&byte)).then(|| i128::from_str_radix(current, 8).ok()).flatten();
    }
    (!current.is_empty() && current.bytes().all(|byte| byte.is_ascii_digit())).then(|| current.parse::<i128>().ok()).flatten()
}

fn parse_shell_int(raw: &str) -> Option<i128> {
    let mut current = strip_outer_parens(raw);
    let mut sign: i128 = 1;
    for _ in 0..8 {
        if let Some(rest) = current.strip_prefix('+') {
            current = strip_outer_parens(rest);
            continue;
        }
        if let Some(rest) = current.strip_prefix('-') {
            sign = -sign;
            current = strip_outer_parens(rest);
            continue;
        }
        break;
    }
    Some(sign.saturating_mul(parse_unsigned_shell_int(current)?))
}

fn split_top_level_operator(expr: &str) -> Option<(&str, &str, &str)> {
    let bytes = expr.as_bytes();
    let mut depth = 0_usize;
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'(' {
            depth += 1;
        }
        if bytes[index] == b')' {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 && bytes[index + 1] == b'=' && matches!(bytes[index], b'=' | b'!') {
            return Some((&expr[..index], &expr[index..index + 2], &expr[index + 2..]));
        }
        index += 1;
    }
    None
}

fn eval_shell_arith_value(current: &str) -> Option<bool> {
    if let Some((left, operator, right)) = split_top_level_operator(current) {
        let left_int = parse_shell_int(left)?;
        let right_int = parse_shell_int(right)?;
        return Some(if operator == "==" { left_int == right_int } else { left_int != right_int });
    }
    Some(parse_shell_int(current)? != 0)
}

fn eval_shell_arith(raw: &str) -> Option<bool> {
    let mut current = strip_outer_parens(raw);
    let mut is_negated = false;
    for _ in 0..8 {
        let Some(rest) = current.strip_prefix('!') else {
            break;
        };
        if rest.starts_with('=') {
            break;
        }
        is_negated = !is_negated;
        current = strip_outer_parens(rest);
    }
    let truth = eval_shell_arith_value(current)?;
    Some(if is_negated { !truth } else { truth })
}

fn find_double_paren_end(text: &str, body_start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut index = body_start;
    while index + 1 < bytes.len() {
        if bytes[index] == b'(' {
            depth += 1;
            index += 1;
            continue;
        }
        if bytes[index] == b')' {
            if depth == 0 && bytes[index + 1] == b')' {
                return Some(index);
            }
            depth = depth.saturating_sub(1);
        }
        index += 1;
    }
    None
}

fn for_middle_clause(body: &str) -> Option<&str> {
    let mut semicolons = Vec::new();
    let mut depth = 0_usize;
    for (index, byte) in body.bytes().enumerate() {
        if byte == b'(' {
            depth += 1;
        }
        if byte == b')' {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 && byte == b';' {
            semicolons.push(index);
        }
    }
    if semicolons.len() != 2 {
        return None;
    }
    Some(body[semicolons[0] + 1..semicolons[1]].trim())
}

fn unquote_constant_operand(token: &str) -> Option<&str> {
    if let Some(inner) = token.strip_prefix('\'').and_then(|tail| tail.strip_suffix('\'')) {
        return Some(inner);
    }
    if let Some(inner) = token.strip_prefix('"').and_then(|tail| tail.strip_suffix('"')) {
        return (!inner.contains(['$', '`', '\\'])).then_some(inner);
    }
    (!token.contains(['$', '`', '\\', '"', '\''])).then_some(token)
}

fn is_constant_test_condition(body: &str) -> bool {
    let parts: Vec<&str> = body.split_whitespace().collect();
    if parts.len() != 3 {
        return false;
    }
    let (Some(left), operator, Some(right)) = (unquote_constant_operand(parts[0]), parts[1], unquote_constant_operand(parts[2])) else {
        return false;
    };
    match operator {
        "=" | "==" => left == right,
        "-eq" => parse_shell_int(left).zip(parse_shell_int(right)).is_some_and(|(first, second)| first == second),
        _ => false,
    }
}

pub fn shell_constant_loops(code: &str) -> Vec<usize> {
    let mut truthy: HashMap<&str, usize> = HashMap::new();
    for capture in SHELL_CONST_TRUE.captures_in(code) {
        *truthy.entry(capture.group(1)).or_default() += 1;
    }
    let mut total: HashMap<&str, usize> = HashMap::new();
    for capture in SHELL_ASSIGN_ANY.captures_in(code) {
        *total.entry(capture.group(1)).or_default() += 1;
    }
    let constant_true: HashSet<&str> = truthy.into_iter().filter(|(name, count)| total.get(name) == Some(count)).map(|(name, _)| name).collect();
    SHELL_WHILE_VAR
        .captures_in(code)
        .into_iter()
        .filter(|found| constant_true.contains(if !found.group(1).is_empty() { found.group(1) } else { found.group(2) }))
        .map(|found| found.range.start)
        .collect()
}

pub fn shell_test_loops(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for found in SHELL_TEST.captures_in(masked.text) {
        if !masked.code[found.range.start..].starts_with("while") {
            continue;
        }
        let open_bracket = found.group(1);
        let close_bracket = found.group(3);
        if open_bracket.len() == close_bracket.len() && is_constant_test_condition(found.group(2)) {
            offsets.push(found.range.start);
        }
    }
    offsets
}

pub fn shell_arithmetic_loops(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for found in SHELL_ARITH_HEAD.captures_in(masked.text) {
        let keyword = found.group(1);
        if !masked.code[found.range.start..].starts_with(keyword) {
            continue;
        }
        let Some(body_end) = find_double_paren_end(masked.text, found.range.end) else {
            continue;
        };
        let body = &masked.text[found.range.end..body_end];
        let is_endless = match keyword {
            "while" => eval_shell_arith(body) == Some(true),
            "until" => eval_shell_arith(body) == Some(false),
            "for" => for_middle_clause(body).is_some_and(|middle| middle.is_empty() || eval_shell_arith(middle) == Some(true)),
            _ => false,
        };
        if is_endless {
            offsets.push(found.range.start);
        }
    }
    offsets
}
