const MAX_OPERANDS: usize = 32;
const MAX_PLAIN_SCAN_BYTES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShellContext {
    SingleQuote,
    DoubleQuote,
    Paren,
    Brace,
}

fn advance_shell_context(text: &str, index: usize, stack: &mut Vec<ShellContext>) -> usize {
    let bytes = text.as_bytes();
    let byte = bytes[index];
    let top = stack.last().copied();
    if top == Some(ShellContext::SingleQuote) {
        if byte == b'\'' {
            stack.pop();
        }
        return index + text[index..].chars().next().map_or(1, char::len_utf8);
    }
    if byte == b'\\' && index + 1 < bytes.len() {
        return index + 1 + text[index + 1..].chars().next().map_or(1, char::len_utf8);
    }
    if byte == b'"' {
        if top == Some(ShellContext::DoubleQuote) {
            stack.pop();
            return index + 1;
        }
        stack.push(ShellContext::DoubleQuote);
        return index + 1;
    }
    if byte == b'\'' && top != Some(ShellContext::DoubleQuote) {
        stack.push(ShellContext::SingleQuote);
        return index + 1;
    }
    if byte == b'$' && bytes.get(index + 1) == Some(&b'(') {
        stack.push(ShellContext::Paren);
        return index + 2;
    }
    if byte == b'$' && bytes.get(index + 1) == Some(&b'{') {
        stack.push(ShellContext::Brace);
        return index + 2;
    }
    if top == Some(ShellContext::Paren) && byte == b'(' {
        stack.push(ShellContext::Paren);
    }
    if top == Some(ShellContext::Paren) && byte == b')' {
        stack.pop();
    }
    if top == Some(ShellContext::Brace) && byte == b'}' {
        stack.pop();
    }
    index + text[index..].chars().next().map_or(1, char::len_utf8)
}

fn is_redirection_ampersand(bytes: &[u8], index: usize) -> bool {
    let is_after_angle = index > 0 && matches!(bytes[index - 1], b'>' | b'<');
    let is_before_gt = bytes.get(index + 1) == Some(&b'>');
    is_after_angle || is_before_gt
}

fn should_split_before_angle(tail: &str, start: usize, index: usize) -> bool {
    if index <= start {
        return false;
    }
    let prefix = &tail[start..index];
    let is_io_number = prefix.bytes().all(|byte| byte.is_ascii_digit());
    let continues_redirect = prefix.contains(['<', '>']) || prefix == "&";
    !is_io_number && !continues_redirect
}

pub fn scan_shell_word_from(tail: &str, start: usize) -> usize {
    let bytes = tail.as_bytes();
    let mut index = start;
    let mut stack = Vec::new();
    while index < bytes.len() {
        let byte = bytes[index];
        if stack.is_empty() {
            let is_separator = byte.is_ascii_whitespace() || b";|)".contains(&byte) || (byte == b'&' && !is_redirection_ampersand(bytes, index));
            if is_separator || (matches!(byte, b'<' | b'>') && should_split_before_angle(tail, start, index)) {
                break;
            }
        }
        index = advance_shell_context(tail, index, &mut stack);
    }
    index
}

pub fn split_shell_operands(tail: &str) -> Vec<&str> {
    let mut operands = Vec::new();
    let bytes = tail.as_bytes();
    let mut index = 0;
    let mut plain_bytes = 0_usize;
    while index < bytes.len() && operands.len() < MAX_OPERANDS {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() && bytes[index] != b'\n' {
            index += 1;
        }
        if index >= bytes.len() || b"\n;|)#".contains(&bytes[index]) || (bytes[index] == b'&' && !is_redirection_ampersand(bytes, index)) {
            break;
        }
        let start = index;
        index = scan_shell_word_from(tail, start);
        if index == start {
            break;
        }
        let word = &tail[start..index];
        operands.push(word);
        if !word.contains("$((") {
            plain_bytes += word.len();
            if plain_bytes >= MAX_PLAIN_SCAN_BYTES {
                break;
            }
        }
    }
    operands
}

pub fn is_shell_redirection(operand: &str) -> bool {
    let bytes = operand.as_bytes();
    let mut stack = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if stack.is_empty() && matches!(bytes[index], b'<' | b'>') {
            return true;
        }
        index = advance_shell_context(operand, index, &mut stack);
    }
    false
}

pub fn strip_matching_quotes(text: &str) -> &str {
    if let Some(inner) = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        return inner;
    }
    if let Some(inner) = text.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
        return inner;
    }
    text
}

pub fn find_balanced_arithmetic_end(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 2_usize;
    let mut index = open + 3;
    while index < bytes.len() {
        match bytes[index] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

pub fn extract_arithmetic_body(operand: &str) -> Option<&str> {
    let outer_unquoted = strip_matching_quotes(operand.trim());
    let without_unit = outer_unquoted.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(outer_unquoted);
    let core = strip_matching_quotes(without_unit);
    if !core.starts_with("$((") {
        return None;
    }
    let end = find_balanced_arithmetic_end(core, 0)?;
    if end != core.len() {
        return None;
    }
    let inner = &core[3..end - 2];
    (!inner.trim().is_empty()).then_some(inner)
}

fn decode_hex_digits(bytes: &[u8], start: usize, max_digits: usize) -> Option<(u32, usize)> {
    let mut end = start;
    while end < bytes.len() && end - start < max_digits && bytes[end].is_ascii_hexdigit() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let hex = std::str::from_utf8(&bytes[start..end]).ok()?;
    Some((u32::from_str_radix(hex, 16).ok()?, end))
}

fn decode_ansi_c_escape(word: &str, backslash: usize, out: &mut String) -> usize {
    let bytes = word.as_bytes();
    let Some(&esc) = bytes.get(backslash + 1) else {
        out.push('\\');
        return backslash + 1;
    };
    match esc {
        b'x' => {
            if let Some((code, next)) = decode_hex_digits(bytes, backslash + 2, 2) {
                out.push(char::from(code as u8));
                return next;
            }
            out.push('x');
            backslash + 2
        }
        b'u' | b'U' => {
            let max_digits = if esc == b'u' { 4 } else { 8 };
            if let Some((code, next)) = decode_hex_digits(bytes, backslash + 2, max_digits)
                && let Some(decoded) = char::from_u32(code)
            {
                out.push(decoded);
                return next;
            }
            out.push(char::from(esc));
            backslash + 2
        }
        b'0'..=b'7' => {
            let mut end = backslash + 1;
            let mut value = 0_u32;
            while end < bytes.len() && end - (backslash + 1) < 3 && (b'0'..=b'7').contains(&bytes[end]) {
                value = value * 8 + u32::from(bytes[end] - b'0');
                end += 1;
            }
            out.push(char::from((value & 0xff) as u8));
            end
        }
        b'n' => {
            out.push('\n');
            backslash + 2
        }
        b't' => {
            out.push('\t');
            backslash + 2
        }
        b'r' => {
            out.push('\r');
            backslash + 2
        }
        _ => {
            let next = word[backslash + 1..].chars().next();
            out.extend(next);
            backslash + 1 + next.map_or(1, char::len_utf8)
        }
    }
}

fn consume_ansi_c_quote(word: &str, start: usize, out: &mut String) -> usize {
    let bytes = word.as_bytes();
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\'' {
            return index + 1;
        }
        if byte == b'\\' {
            index = decode_ansi_c_escape(word, index, out);
            continue;
        }
        let Some(letter) = word[index..].chars().next() else {
            break;
        };
        out.push(letter);
        index += letter.len_utf8();
    }
    index
}

pub fn unquote_shell_word(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let bytes = word.as_bytes();
    let mut index = 0;
    let mut quote: u8 = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote == 0 && byte == b'$' && bytes.get(index + 1) == Some(&b'\'') {
            index = consume_ansi_c_quote(word, index + 2, &mut out);
            continue;
        }
        if quote == 0 && byte == b'$' && bytes.get(index + 1) == Some(&b'"') {
            quote = b'"';
            index += 2;
            continue;
        }
        if quote == 0 && matches!(byte, b'\'' | b'"') {
            quote = byte;
            index += 1;
            continue;
        }
        if quote != 0 && byte == quote {
            quote = 0;
            index += 1;
            continue;
        }
        if quote != b'\'' && byte == b'\\' && index + 1 < bytes.len() {
            let next = word[index + 1..].chars().next();
            out.extend(next);
            index += 1 + next.map_or(1, char::len_utf8);
            continue;
        }
        let Some(letter) = word[index..].chars().next() else {
            break;
        };
        out.push(letter);
        index += letter.len_utf8();
    }
    out
}

pub fn scan_shell_word_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut index = start;
    let mut quote: u8 = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote == 0 && (byte.is_ascii_whitespace() || b";&|()".contains(&byte)) {
            break;
        }
        if quote != b'\'' && byte == b'\\' && index + 1 < bytes.len() {
            index += 1 + text[index + 1..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        if quote == 0 && byte == b'$' && bytes.get(index + 1) == Some(&b'\'') {
            let mut decoded = String::new();
            index = consume_ansi_c_quote(text, index + 2, &mut decoded);
            continue;
        }
        if quote == 0 && matches!(byte, b'\'' | b'"') {
            quote = byte;
            index += 1;
            continue;
        }
        if quote == byte {
            quote = 0;
            index += 1;
            continue;
        }
        index += text[index..].chars().next().map_or(1, char::len_utf8);
    }
    index
}
