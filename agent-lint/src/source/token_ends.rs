use crate::text::{floor_boundary, is_word_byte};

const URL_SCHEMES: [&str; 6] = ["https:", "http:", "wss:", "ws:", "ftp:", "file:"];
const TRIPLE_QUOTES: [&str; 2] = ["\"\"\"", "'''"];
const MAX_INLINE_CODE_BYTES: usize = 2000;

pub fn end_of_line(text: &str, start: usize) -> usize {
    text[start..].find('\n').map_or(text.len(), |length| start + length)
}

fn line_end_when(text: &str, start: usize, opening: &str, is_comment: impl Fn() -> bool) -> Option<usize> {
    (text[start..].starts_with(opening) && is_comment()).then(|| end_of_line(text, start))
}

pub fn line_end_from(text: &str, start: usize, opening: &str) -> Option<usize> {
    line_end_when(text, start, opening, || true)
}

pub fn escape_end(text: &str, start: usize) -> Option<usize> {
    let escaped = text[start..].strip_prefix('\\')?.chars().next()?;
    Some(start + 1 + escaped.len_utf8())
}

pub fn block_end(text: &str, start: usize, opening: &str, closing: &str) -> Option<usize> {
    let body = text[start..].strip_prefix(opening)?;
    Some(body.find(closing).map_or(text.len(), |length| start + opening.len() + length + closing.len()))
}

pub fn nested_block_end(text: &str, start: usize, opening: &str, closing: &str) -> Option<usize> {
    let body = text[start..].strip_prefix(opening)?;
    let mut depth = 1;
    let mut skipped_until = 0;
    for (offset, _) in body.char_indices() {
        if offset < skipped_until {
            continue;
        }
        if body[offset..].starts_with(opening) {
            depth += 1;
            skipped_until = offset + opening.len();
        }
        if body[offset..].starts_with(closing) {
            depth -= 1;
            skipped_until = offset + closing.len();
        }
        if depth == 0 {
            return Some(start + opening.len() + skipped_until);
        }
    }
    Some(text.len())
}

pub fn slash_block_end(text: &str, start: usize) -> Option<usize> {
    block_end(text, start, "/*", "*/")
}

fn is_run_by_the_database(text: &str, start: usize) -> bool {
    let first_word = |body: &str| body.trim_start().split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_').next().unwrap_or_default().to_owned();
    let is_statement = |word: &str| word.len() > 1 && !word.contains(|letter: char| letter.is_ascii_lowercase());
    text[start..].starts_with("/*+") || text[start..].strip_prefix("/*!").is_some_and(|body| is_statement(&first_word(body)))
}

pub fn sql_block_end(text: &str, start: usize) -> Option<usize> {
    if is_run_by_the_database(text, start) { None } else { slash_block_end(text, start) }
}

fn long_bracket_level(text: &str, start: usize) -> Option<usize> {
    let after_bracket = text[start..].strip_prefix('[')?;
    let level = after_bracket.bytes().take_while(|byte| *byte == b'=').count();
    after_bracket[level..].starts_with('[').then_some(level)
}

pub fn long_bracket_end(text: &str, start: usize) -> Option<usize> {
    let level = long_bracket_level(text, start)?;
    let closing = format!("]{}]", "=".repeat(level));
    let body_start = start + level + 2;
    Some(text[body_start..].find(&closing).map_or(text.len(), |length| body_start + length + closing.len()))
}

pub fn long_comment_end(text: &str, start: usize) -> Option<usize> {
    if !text[start..].starts_with("--[") {
        return None;
    }
    long_bracket_end(text, start + 2)
}

fn byte_before(text: &str, start: usize) -> Option<u8> {
    start.checked_sub(1).map(|before| text.as_bytes()[before])
}

fn follows_url_scheme(text: &str, start: usize) -> bool {
    let before = &text[floor_boundary(text, start.saturating_sub(8))..start];
    URL_SCHEMES.iter().any(|scheme| before.strip_suffix(scheme).is_some_and(|earlier| !earlier.bytes().last().is_some_and(is_word_byte)))
}

pub fn slash_comment_end(text: &str, start: usize) -> Option<usize> {
    line_end_when(text, start, "//", || !follows_url_scheme(text, start))
}

pub fn attached_slash_end(text: &str, start: usize) -> Option<usize> {
    let is_inside_a_value = || byte_before(text, start).is_some_and(|before| is_word_byte(before) || b":\"'".contains(&before));
    line_end_when(text, start, "//", || !is_inside_a_value())
}

pub fn style_url_end(text: &str, start: usize) -> Option<usize> {
    let body = text[start..].strip_prefix('(').filter(|_| text[..start].ends_with("url"))?;
    let Some(length) = body.find([')', '\n']) else {
        return Some(text.len());
    };
    Some(start + 1 + length + usize::from(body[length..].starts_with(')')))
}

fn starts_a_word(text: &str, start: usize) -> bool {
    text[..start].chars().next_back().is_none_or(|before| before.is_whitespace() || ";()&|".contains(before))
}

pub fn spaced_hash_end(text: &str, start: usize) -> Option<usize> {
    line_end_when(text, start, "#", || starts_a_word(text, start))
}

fn follows_space(text: &str, start: usize) -> bool {
    byte_before(text, start).is_none_or(|before| before.is_ascii_whitespace())
}

pub fn isolated_hash_end(text: &str, start: usize) -> Option<usize> {
    line_end_when(text, start, "#", || follows_space(text, start))
}

pub fn conf_hash_end(text: &str, start: usize) -> Option<usize> {
    let is_first_on_its_line = || text[..start].trim_end_matches([' ', '\t']).bytes().last().is_none_or(|before| before == b'\n');
    let is_followed_by_space = || text[start + 1..].starts_with([' ', '\t']);
    line_end_when(text, start, "#", || follows_space(text, start) && (is_followed_by_space() || is_first_on_its_line()))
}

pub fn make_hash_end(text: &str, start: usize) -> Option<usize> {
    let is_silenced_recipe = || text[..start].trim_end_matches(['@', '-', '+']).ends_with('\t');
    line_end_when(text, start, "#", || follows_space(text, start) || is_silenced_recipe())
}

pub fn php_hash_end(text: &str, start: usize) -> Option<usize> {
    line_end_when(text, start, "#", || starts_a_word(text, start) && !text[start..].starts_with("#["))
}

pub fn page_markup_end(text: &str, start: usize) -> Option<usize> {
    let is_page_start = start == 0 && !text.starts_with("<?");
    if !is_page_start && !text[start..].starts_with("?>") {
        return None;
    }
    let next_code = text[start..].find("<?").map(|length| start + length);
    if is_page_start { next_code } else { Some(next_code.unwrap_or(text.len())) }
}

fn quoted_by(text: &str, start: usize, quote: u8, spans_lines: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes[start] != quote {
        return None;
    }
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' if !spans_lines => return None,
            b'\\' => index = escape_end(text, index)?,
            byte if byte == quote => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

pub fn double_quoted_end(text: &str, start: usize) -> Option<usize> {
    quoted_by(text, start, b'"', false)
}

pub fn quoted_end(text: &str, start: usize) -> Option<usize> {
    double_quoted_end(text, start).or_else(|| quoted_by(text, start, b'\'', false))
}

pub fn multiline_quoted_end(text: &str, start: usize) -> Option<usize> {
    quoted_by(text, start, b'"', true)
}

pub fn php_quoted_end(text: &str, start: usize) -> Option<usize> {
    multiline_quoted_end(text, start).or_else(|| quoted_by(text, start, b'\'', true))
}

pub fn sql_quoted_end(text: &str, start: usize) -> Option<usize> {
    quoted_end(text, start).or_else(|| doubled_quote_end(text, start))
}

pub fn literal_quoted_end(text: &str, start: usize) -> Option<usize> {
    let body = text[start..].strip_prefix('\'')?;
    let length = body.find(['\'', '\n'])?;
    body[length..].starts_with('\'').then_some(start + length + 2)
}

fn doubled_quote_end(text: &str, start: usize) -> Option<usize> {
    text[start..].strip_prefix('\'')?;
    let mut body_start = start + 1;
    while let Some(length) = text[body_start..].find('\'') {
        let after_quote = body_start + length + 1;
        if !text[after_quote..].starts_with('\'') {
            return Some(after_quote);
        }
        body_start = after_quote + 1;
    }
    None
}

pub fn yaml_quoted_end(text: &str, start: usize) -> Option<usize> {
    if !text[start..].starts_with(['"', '\'']) || byte_before(text, start).is_some_and(is_word_byte) {
        return None;
    }
    let before = text[..start].trim_end();
    let follows_indicator = before.len() < start && before.ends_with([':', '?', '-']);
    let opens_a_value = follows_indicator || before.ends_with(['[', '{', ',']);
    let across_lines = || multiline_quoted_end(text, start).or_else(|| doubled_quote_end(text, start));
    let on_one_line = || double_quoted_end(text, start).or_else(|| literal_quoted_end(text, start));
    if opens_a_value { across_lines() } else { on_one_line() }
}

pub fn backticked_end(text: &str, start: usize) -> Option<usize> {
    let body = text[start..].strip_prefix('`')?;
    body.find('`').map(|length| start + length + 2)
}

pub fn character_end(text: &str, start: usize) -> Option<usize> {
    let first = text[start..].strip_prefix('\'')?.chars().next()?;
    let after_character = if first == '\\' { escape_end(text, start + 1)? } else { start + 1 + first.len_utf8() };
    text[after_character..].starts_with('\'').then_some(after_character + 1)
}

pub fn erlang_character_end(text: &str, start: usize) -> Option<usize> {
    let character = text[start..].strip_prefix('$')?.chars().next()?;
    if character == '\\' { escape_end(text, start + 1) } else { Some(start + 1 + character.len_utf8()) }
}

pub fn powershell_escape_end(text: &str, start: usize) -> Option<usize> {
    let escaped = text[start..].strip_prefix('`')?.chars().next()?;
    Some(start + 1 + escaped.len_utf8())
}

pub fn powershell_quoted_end(text: &str, start: usize) -> Option<usize> {
    if let Some(body) = text[start..].strip_prefix('\'') {
        return body.find('\'').map(|length| start + length + 2);
    }
    let mut is_escaped = false;
    for (offset, letter) in text[start..].strip_prefix('"')?.char_indices() {
        if letter == '"' && !is_escaped {
            return Some(start + offset + 2);
        }
        is_escaped = letter == '`' && !is_escaped;
    }
    None
}

pub fn triple_quoted_end(text: &str, start: usize) -> Option<usize> {
    let quotes = TRIPLE_QUOTES.into_iter().find(|quotes| text[start..].starts_with(quotes))?;
    let next_quotes = |from: usize| text[from..].find(quotes).map_or(text.len(), |length| from + length);
    let mut index = start + quotes.len();
    let mut closing_start = next_quotes(index);
    while let Some(length) = text[index..closing_start].find('\\') {
        index = escape_end(text, index + length).unwrap_or(text.len());
        if index > closing_start {
            closing_start = next_quotes(index);
        }
    }
    Some((closing_start + quotes.len()).min(text.len()))
}

pub fn template_comment_end(text: &str, start: usize) -> Option<usize> {
    let is_comment = text[start..].starts_with('/') && text[..start].trim_end().ends_with('{');
    if is_comment { slash_block_end(text, start).or_else(|| line_end_from(text, start, "//")) } else { None }
}

pub fn inline_code_end(text: &str, start: usize) -> Option<usize> {
    let fence_length = text[start..].bytes().take_while(|byte| *byte == b'`').count();
    if fence_length == 0 {
        return None;
    }
    let body = &text[start + fence_length..];
    let near = &body[..floor_boundary(body, MAX_INLINE_CODE_BYTES)];
    let paragraph = &near[..near.find("\n\n").unwrap_or(near.len())];
    let mut index = 0;
    while let Some(run_start) = paragraph[index..].find('`').map(|length| index + length) {
        let run_length = paragraph[run_start..].bytes().take_while(|byte| *byte == b'`').count();
        index = run_start + run_length;
        if run_length == fence_length {
            return Some(start + fence_length + index);
        }
    }
    Some(start + fence_length)
}
