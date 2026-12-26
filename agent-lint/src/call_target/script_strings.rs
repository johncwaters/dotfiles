fn hex_escape(rest: &str) -> Option<(char, usize)> {
    if let Some(hex) = rest.strip_prefix('x').and_then(|tail| tail.get(..2)).filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit())) {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|letter| (letter, 3));
    }
    if let Some(braced) = rest.strip_prefix("u{") {
        let end = braced.bytes().take_while(u8::is_ascii_hexdigit).count();
        if end > 0 && braced.as_bytes().get(end) == Some(&b'}') {
            return u32::from_str_radix(&braced[..end], 16).ok().and_then(char::from_u32).map(|letter| (letter, end + 3));
        }
        return None;
    }
    if let Some(hex) = rest.strip_prefix('u').and_then(|tail| tail.get(..4)).filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit())) {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|letter| (letter, 5));
    }
    None
}

fn decode_escape_after_slash(rest: &str) -> Option<(Option<char>, usize)> {
    if let Some((letter, width)) = hex_escape(rest) {
        return Some((Some(letter), width));
    }
    if rest.starts_with("\r\n") {
        return Some((None, 2));
    }
    let next = rest.chars().next()?;
    let width = next.len_utf8();
    if matches!(next, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
        return Some((None, width));
    }
    let mapped = match next {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'b' => '\u{0008}',
        'f' => '\u{000C}',
        'v' => '\u{000B}',
        '0' if !rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit) => '\0',
        other => other,
    };
    Some((Some(mapped), width))
}

pub fn decode_js_escapes(raw: &str) -> String {
    let mut decoded = String::with_capacity(raw.len());
    let mut index = 0;
    let bytes = raw.as_bytes();
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && let Some((letter, width)) = decode_escape_after_slash(&raw[index + 1..])
        {
            decoded.extend(letter);
            index += 1 + width;
            continue;
        }
        let Some(letter) = raw[index..].chars().next() else {
            break;
        };
        decoded.push(letter);
        index += letter.len_utf8();
    }
    decoded
}

pub fn unquote_script(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let quote = *bytes.first()?;
    if bytes.len() < 2 || !matches!(quote, b'\'' | b'"' | b'`') || bytes[bytes.len() - 1] != quote {
        return None;
    }
    let inner = &text[1..text.len() - 1];
    Some(if inner.contains('\\') { decode_js_escapes(inner) } else { inner.to_owned() })
}
