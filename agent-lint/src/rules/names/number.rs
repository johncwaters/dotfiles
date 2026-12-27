const OPERATORS: [char; 4] = ['*', '+', '/', '-'];
const RUST_NUMBER_SUFFIXES: [&str; 14] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];

fn after_digits(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches(|letter: char| letter.is_ascii_digit() || letter == '_' || letter == '.');
    text.starts_with(|letter: char| letter.is_ascii_digit()).then_some(rest)
}

pub fn is_plain_number(text: &str) -> bool {
    let Some(mut rest) = after_digits(text.strip_prefix('-').unwrap_or(text)) else {
        return false;
    };
    while !rest.is_empty() {
        let Some(next) = rest.trim_start().strip_prefix(OPERATORS).and_then(|operand| after_digits(operand.trim_start())) else {
            return false;
        };
        rest = next;
    }
    true
}

const MAX_ZERO_LITERAL_BYTES: usize = 128;

fn is_radix_prefixed(text: &str) -> bool {
    matches!(text.as_bytes().get(..2), Some(b"0x" | b"0X" | b"0b" | b"0B" | b"0o" | b"0O"))
}

fn strip_rust_suffix(text: &str) -> &str {
    let is_radix = is_radix_prefixed(text);
    for suffix in RUST_NUMBER_SUFFIXES {
        if is_radix && matches!(suffix, "f32" | "f64") {
            continue;
        }
        if let Some(prefix) = text.strip_suffix(suffix) {
            let trimmed = prefix.trim_end_matches('_');
            if !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_hexdigit() || matches!(ch, '_' | '.' | 'x' | 'X' | 'b' | 'B' | 'o' | 'O' | 'e' | 'E' | '+' | '-')) {
                return trimmed;
            }
        }
    }
    text
}

pub fn is_zero_literal(text: &str) -> bool {
    let mut trimmed = text.trim();
    if !matches!(trimmed.as_bytes().first(), Some(b'0'..=b'9' | b'.' | b'+' | b'-' | b'(')) {
        return false;
    }
    for _ in 0..8 {
        let Some(inner) = trimmed.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) else {
            break;
        };
        trimmed = inner.trim();
    }
    if trimmed.is_empty() || trimmed.len() > MAX_ZERO_LITERAL_BYTES {
        return false;
    }
    let unsigned = trimmed.strip_prefix(['+', '-']).map_or(trimmed, str::trim_start);
    let core = strip_rust_suffix(unsigned);
    let body = core
        .strip_prefix("0x")
        .or_else(|| core.strip_prefix("0X"))
        .or_else(|| core.strip_prefix("0b"))
        .or_else(|| core.strip_prefix("0B"))
        .or_else(|| core.strip_prefix("0o"))
        .or_else(|| core.strip_prefix("0O"));
    if let Some(radix_digits) = body {
        let cleaned = radix_digits.trim_matches('_');
        return !cleaned.is_empty() && cleaned.bytes().all(|byte| byte == b'0' || byte == b'_');
    }
    let (mantissa, exponent) = match core.split_once(['e', 'E']) {
        Some((head, tail)) => (head, Some(tail)),
        None => (core, None),
    };
    if let Some(exp) = exponent {
        let digits = exp.strip_prefix(['+', '-']).unwrap_or(exp);
        if !digits.bytes().any(|byte| byte.is_ascii_digit()) || !digits.bytes().all(|byte| byte.is_ascii_digit() || byte == b'_') {
            return false;
        }
    }
    let has_zero = mantissa.bytes().any(|byte| byte == b'0');
    let dots = mantissa.bytes().filter(|byte| *byte == b'.').count();
    has_zero && dots <= 1 && mantissa.bytes().all(|byte| matches!(byte, b'0' | b'_' | b'.'))
}
