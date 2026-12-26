const QUOTES: [char; 3] = ['"', '\'', '`'];

pub struct Attribute<'markup> {
    pub name: &'markup str,
    pub value: &'markup str,
}

fn braced_length(text: &str) -> usize {
    let mut depth = 0_usize;
    for (index, letter) in text.char_indices() {
        match letter {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return index + letter.len_utf8();
        }
    }
    text.len()
}

fn value_length(text: &str) -> usize {
    let Some(opening) = text.chars().next() else {
        return 0;
    };
    if QUOTES.contains(&opening) {
        return text[1..].find(opening).map_or(text.len(), |length| length + 2);
    }
    if opening == '\\'
        && let Some(quote) = text.as_bytes().get(1).copied().filter(|byte| matches!(byte, b'"' | b'\''))
    {
        let closer = [b'\\', quote];
        return text.as_bytes()[2..].windows(2).position(|window| window == closer).map_or(text.len(), |length| length + 4);
    }
    if opening == '{' {
        return braced_length(text);
    }
    text.find(char::is_whitespace).unwrap_or(text.len()).max(opening.len_utf8())
}

fn name_length(text: &str) -> usize {
    text.find(|letter: char| letter.is_whitespace() || "=/>{}".contains(letter)).unwrap_or(text.len())
}

pub fn attributes_in(text: &str) -> Vec<Attribute<'_>> {
    let mut attributes = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|letter: char| letter.is_whitespace() || letter == '/');
        let name = &rest[..name_length(rest)];
        if name.is_empty() {
            rest = &rest[value_length(rest)..];
            continue;
        }
        let after_name = &rest[name.len()..];
        let Some(assigned) = after_name.trim_start().strip_prefix('=').map(str::trim_start) else {
            attributes.push(Attribute { name, value: "" });
            rest = after_name;
            continue;
        };
        let value = &assigned[..value_length(assigned)];
        attributes.push(Attribute { name, value });
        rest = &assigned[value.len()..];
    }
    attributes
}
