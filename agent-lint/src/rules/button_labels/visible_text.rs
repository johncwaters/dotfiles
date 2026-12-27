const LEGACY_SYMBOL_ENTITIES: [&str; 38] = [
    "amp", "lt", "gt", "quot", "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3",
    "acute", "micro", "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest", "times", "divide",
];

fn is_visible_word_char(letter: char, next: Option<char>) -> bool {
    letter.is_alphanumeric() && !matches!(next, Some('\u{FE0F}' | '\u{20E3}')) && !matches!(letter, '\u{2139}' | '\u{2460}'..='\u{24FF}' | '\u{2776}'..='\u{2793}' | '\u{1F100}'..='\u{1F1FF}')
}

fn parse_hex_codepoint(digits: &str) -> Option<char> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let significant = match digits.trim_start_matches('0') {
        "" => "0",
        nonzero => nonzero,
    };
    let code = u32::from_str_radix(significant, 16).ok()?;
    Some(char::from_u32(code).unwrap_or('\u{FFFD}'))
}

fn decode_js_escape(after_slash: &str) -> Option<(char, usize)> {
    let first = *after_slash.as_bytes().first()?;
    if first == b'x' {
        return after_slash.get(1..3).and_then(parse_hex_codepoint).map(|decoded| (decoded, 3));
    }
    if first == b'u' {
        if let Some(braced) = after_slash.strip_prefix("u{") {
            let end = braced.find('}')?;
            return parse_hex_codepoint(&braced[..end]).map(|decoded| (decoded, end + 3));
        }
        return after_slash.get(1..5).and_then(parse_hex_codepoint).map(|decoded| (decoded, 5));
    }
    let mapped = match first {
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'v' => '\x0b',
        b'f' => '\x0c',
        b'b' => '\x08',
        b'0' => '\0',
        b'\\' => '\\',
        b'\'' => '\'',
        b'"' => '"',
        b'`' => '`',
        _ => return None,
    };
    Some((mapped, 1))
}

fn next_rendered_char(text: &str, offset: usize) -> Option<(char, usize)> {
    let rest = text.get(offset..)?;
    if let Some(after_slash) = rest.strip_prefix('\\')
        && let Some((decoded, consumed)) = decode_js_escape(after_slash)
    {
        return Some((decoded, offset + 1 + consumed));
    }
    let letter = rest.chars().next()?;
    Some((letter, offset + letter.len_utf8()))
}

fn skip_html_entity(text: &str, after_amp: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let first = *bytes.get(after_amp)?;
    if first == b'#' {
        let is_hex = matches!(bytes.get(after_amp + 1), Some(b'x' | b'X'));
        let digits_start = after_amp + 1 + usize::from(is_hex);
        let digits_end = bytes[digits_start..].iter().position(|byte| !(byte.is_ascii_digit() || (is_hex && byte.is_ascii_hexdigit()))).map_or(bytes.len(), |len| digits_start + len);
        if digits_end == digits_start {
            return None;
        }
        return Some(digits_end + usize::from(bytes.get(digits_end) == Some(&b';')));
    }
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let word_end = bytes[after_amp..].iter().position(|byte| !byte.is_ascii_alphanumeric()).map_or(bytes.len(), |len| after_amp + len);
    let name = &text[after_amp..word_end];
    if bytes.get(word_end) == Some(&b';') && (2..=32).contains(&name.len()) {
        return Some(word_end + 1);
    }
    LEGACY_SYMBOL_ENTITIES.iter().any(|entity| name.eq_ignore_ascii_case(entity)).then_some(word_end)
}

fn has_visible_word_text(text: &str) -> bool {
    let mut offset = 0;
    while let Some((letter, next_offset)) = next_rendered_char(text, offset) {
        if letter == '&'
            && let Some(after_entity) = skip_html_entity(text, next_offset)
        {
            offset = after_entity;
            continue;
        }
        let next = next_rendered_char(text, next_offset).map(|(following, _)| following);
        if is_visible_word_char(letter, next) {
            return true;
        }
        offset = next_offset;
    }
    false
}

fn balanced_brace_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let (mut index, mut depth, mut quote) = (0_usize, 0_usize, None::<u8>);
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            index += 1 + usize::from(byte == b'\\');
            quote = (byte != active).then_some(active);
            continue;
        }
        if bytes[index..].starts_with(b"/*") {
            index += 4 + text[index + 2..].find("*/")?;
            continue;
        }
        if bytes[index..].starts_with(b"//") {
            index += 3 + text[index + 2..].find('\n')?;
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        depth = depth + usize::from(byte == b'{') - usize::from(byte == b'}');
        index += 1;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

fn trim_expr_comments(mut expr: &str) -> &str {
    loop {
        expr = expr.trim();
        if let Some(after_open) = expr.strip_prefix("/*") {
            let Some(end) = after_open.find("*/") else {
                return "";
            };
            expr = &after_open[end + 2..];
            continue;
        }
        if let Some(after_slashes) = expr.strip_prefix("//") {
            let Some(end) = after_slashes.find('\n') else {
                return "";
            };
            expr = &after_slashes[end + 1..];
            continue;
        }
        if let Some(before_close) = expr.strip_suffix("*/")
            && let Some(start) = before_close.rfind("/*")
        {
            expr = &before_close[..start];
            continue;
        }
        return expr;
    }
}

fn strip_outer_parens(expr: &str) -> &str {
    let Some(inner) = expr.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) else {
        return expr;
    };
    let (mut depth, mut quote, bytes) = (1_usize, None::<u8>, inner.as_bytes());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            index += 1 + usize::from(byte == b'\\');
            quote = (byte != active).then_some(active);
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        depth = depth + usize::from(byte == b'(') - usize::from(byte == b')');
        if depth == 0 {
            return expr;
        }
        index += 1;
    }
    inner
}

fn strip_single_string_literal(expr: &str) -> Option<&str> {
    let bytes = expr.as_bytes();
    let quote = *bytes.first()?;
    if !matches!(quote, b'\'' | b'"' | b'`') || bytes.len() < 2 || bytes.last() != Some(&quote) {
        return None;
    }
    let inner = &expr[1..expr.len() - 1];
    let inner_bytes = inner.as_bytes();
    let mut index = 0;
    while index < inner_bytes.len() {
        let byte = inner_bytes[index];
        if byte == b'\\' {
            index += 2;
            continue;
        }
        if byte == quote || (quote == b'`' && inner_bytes[index..].starts_with(b"${")) {
            return None;
        }
        index += 1;
    }
    Some(inner)
}

fn skip_jsx_tag(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut index, mut quote) = (start + 1, None::<u8>);
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            index += 1 + usize::from(byte == b'\\');
            quote = (byte != active).then_some(active);
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte == b'{' {
            index += balanced_brace_end(&text[index..])?;
            continue;
        }
        index += 1;
        if byte == b'>' {
            return Some(index);
        }
    }
    None
}

fn html_fragment_has_visible_word(html: &str) -> bool {
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        if has_visible_word_text(&rest[..open]) {
            return true;
        }
        let Some(after_tag) = skip_jsx_tag(rest, open) else {
            return false;
        };
        rest = &rest[after_tag..];
    }
    has_visible_word_text(rest)
}

fn scalar_expr_has_visible_word(raw_expr: &str) -> bool {
    let mut expr = raw_expr;
    let mut is_html = false;
    for _ in 0..4 {
        expr = strip_outer_parens(trim_expr_comments(expr));
        let Some(after_html) = expr.strip_prefix("@html").filter(|rest| rest.starts_with(|letter: char| letter.is_whitespace() || matches!(letter, '\'' | '"' | '`' | '('))) else {
            break;
        };
        expr = after_html;
        is_html = true;
    }
    if expr.is_empty()
        || matches!(expr, "null" | "undefined" | "false" | "true" | "void 0")
        || expr.starts_with("@render")
        || expr.starts_with("@debug")
        || expr.starts_with("@const")
        || expr.starts_with(['#', ':', '/'])
    {
        return false;
    }
    if expr.starts_with('<') && expr.ends_with('>') {
        return html_fragment_has_visible_word(expr);
    }
    if let Some(literal) = strip_single_string_literal(expr) {
        if is_html {
            return html_fragment_has_visible_word(literal);
        }
        return has_visible_word_text(literal);
    }
    true
}

fn jsx_has_visible_word_text(jsx: &str) -> bool {
    let mut offset = 0;
    let bytes = jsx.as_bytes();
    while offset < bytes.len() {
        let rest = &jsx[offset..];
        let next_special = rest.find(['<', '{']).unwrap_or(rest.len());
        if has_visible_word_text(&rest[..next_special]) {
            return true;
        }
        offset += next_special;
        if offset >= bytes.len() {
            break;
        }
        if bytes[offset] == b'<' {
            let Some(after_tag) = skip_jsx_tag(jsx, offset) else {
                return false;
            };
            offset = after_tag;
            continue;
        }
        let Some(end) = balanced_brace_end(&jsx[offset..]) else {
            return false;
        };
        if scalar_expr_has_visible_word(&jsx[offset + 1..offset + end - 1]) {
            return true;
        }
        offset += end;
    }
    false
}

fn expr_has_visible_word(raw_expr: &str) -> bool {
    let normalized = strip_outer_parens(trim_expr_comments(raw_expr));
    if normalized.starts_with('<') && normalized.ends_with('>') {
        return jsx_has_visible_word_text(normalized);
    }
    scalar_expr_has_visible_word(normalized)
}

pub(super) fn has_rendered_word_text(text: &str) -> bool {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        if has_visible_word_text(&rest[..open]) {
            return true;
        }
        let Some(end) = balanced_brace_end(&rest[open..]) else {
            return false;
        };
        let inner = &rest[open + 1..open + end - 1];
        let expr = inner.strip_prefix('{').and_then(|mid| mid.strip_suffix('}')).unwrap_or(inner);
        if expr_has_visible_word(expr) {
            return true;
        }
        rest = &rest[open + end..];
    }
    has_visible_word_text(rest)
}

pub(super) fn has_constant_text_beside_ternary(label: &str) -> bool {
    let mut rest = label;
    while let Some(open) = rest.find('{') {
        if has_visible_word_text(&rest[..open]) {
            return true;
        }
        let Some(end) = balanced_brace_end(&rest[open..]) else {
            return false;
        };
        rest = &rest[open + end..];
    }
    has_visible_word_text(rest)
}

pub(super) fn visible_attr_has_word_text(is_vue: bool, raw_value: &str, unquoted: Option<&str>) -> bool {
    let trimmed = raw_value.trim();
    if is_vue {
        return expr_has_visible_word(unquoted.unwrap_or(trimmed));
    }
    if trimmed.starts_with('{') && balanced_brace_end(trimmed) == Some(trimmed.len()) {
        return expr_has_visible_word(&trimmed[1..trimmed.len() - 1]);
    }
    has_rendered_word_text(unquoted.unwrap_or(trimmed))
}
