use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::comments::RunLine;
use crate::text::is_word_byte;

const TYPED_TAGS: [&str; 14] = ["param", "return", "returns", "type", "property", "prop", "satisfies", "enum", "extends", "augments", "implements", "var", "use", "mixin"];
const NAMED_TAGS: [&str; 5] = ["typedef", "callback", "this", "typeParam", "template"];
const MODIFIER_TAGS: [&str; 10] = ["deprecated", "override", "internal", "public", "private", "protected", "readonly", "overload", "class", "constructor"];
const MODIFIERS_WITH_A_TYPE: [&str; 3] = ["public", "private", "protected"];
const TYPE_OPERATORS: [&str; 13] = ["extends", "infer", "is", "asserts", "keyof", "typeof", "readonly", "unique", "new", "in", "out", "abstract", "function"];
const MIN_PROSE_WORDS: usize = 3;
const NAMING_TAGS: [&str; 8] = ["param", "property", "prop", "typedef", "callback", "typeParam", "template", "var"];
const MAX_TAGS_PER_LINE: usize = 16;

static NAME: Pattern = Pattern::new(r"^(?:<\w+>|(?:\.{3}|&)?\$?[\w$]+(?:\[\])?(?:\.[\w$]+(?:\[\])?)*)$");
static DEFAULTED_NAME: Pattern = Pattern::new(r"^\[[\w$.\[\]]+(?:\s*=.*)?\]$");
static TYPE_PARAMETERS: Pattern = Pattern::new(r"^(?:const\s+)?[\w$]+(?:\s*,\s*[\w$]+)*(?:\s+(?:of|extends)\s+\S+)?(?:\s*=\s*\S+)?$");
static IMPORT: Pattern = Pattern::new(r#"^(?:type\s+)?(?:\{[^}]*\}|\*\s+as\s+[\w$]+|[\w$]+(?:\s*,\s*\{[^}]*\})?)(?:\s+from\s+(?:"[^"\s]+"|'[^'\s]+'))?$|^\{[^}]*$"#);
static DIRECTION: Pattern = Pattern::new(r"^\[(?:in|out|in,\s*out)\]$");
static PRAGMA: Pattern = Pattern::new(concat!(
    r"^(?://|/\*\*?|\*)[ \t]*@(?:",
    r"(?:vitest|jest)-environment[ \t]+(?:[a-z][a-z0-9]*(?:-[a-z0-9]+){0,2}|(?:\.{1,2}/)+\w+(?:[.-]\w+){0,3}(?:/\w+(?:[.-]\w+){0,3})*)",
    r"|jsx(?:Frag)?[ \t]+[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)?",
    r"|jsxImportSource[ \t]+(?:@[a-z0-9][a-z0-9_]*(?:[.-][a-z0-9_]+){0,2}/)?[a-z0-9][a-z0-9_]*(?:[.-][a-z0-9_]+){0,2}(?:/[a-z0-9][a-z0-9_]*(?:[.-][a-z0-9_]+){0,2})?",
    r"|jsxRuntime[ \t]+(?:classic|automatic)",
    r")[ \t]*(?:\*/)?$",
));
const MAX_PRAGMA_LENGTH: usize = 120;

pub fn is_pragma(line: &str, is_in_doc_block: bool, language: Language) -> bool {
    let is_script = matches!(language, Language::TypeScript | Language::Tsx);
    is_script && line.len() <= MAX_PRAGMA_LENGTH && (is_in_doc_block || !line.starts_with('*')) && PRAGMA.matches(line)
}

fn closing_index(text: &str, [opening, closing]: [char; 2]) -> Option<usize> {
    let mut depth = 0;
    for (index, letter) in text.char_indices() {
        if letter == opening {
            depth += 1;
        }
        if letter == closing {
            depth -= 1;
        }
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

fn reads_as_words(text: &str) -> bool {
    let unquoted = text.split(['"', '\'', '`']).step_by(2);
    let mut bare_words = 0;
    unquoted.flat_map(str::split_whitespace).any(|word| {
        let is_bare = word.bytes().all(is_word_byte) && !TYPE_OPERATORS.contains(&word);
        bare_words = if is_bare { bare_words + 1 } else { 0 };
        bare_words >= MIN_PROSE_WORDS
    })
}

fn type_and_rest(text: &str) -> (&str, Option<&str>) {
    if !text.starts_with('{') {
        return ("", Some(text));
    }
    closing_index(text, ['{', '}']).map_or((text, None), |closing| (&text[1..closing], Some(text[closing + 1..].trim_start())))
}

fn after_bare_type(text: &str) -> &str {
    let mut depth = 0_usize;
    let mut earlier = ' ';
    for (index, letter) in text.char_indices() {
        if "<({[".contains(letter) {
            depth += 1;
        }
        if ">)}]".contains(letter) {
            depth = depth.saturating_sub(1);
        }
        if letter == ' ' && depth == 0 && !":|&,".contains(earlier) {
            return text[index..].trim_start();
        }
        earlier = letter;
    }
    ""
}

fn is_name(text: &str) -> bool {
    text.is_empty() || NAME.matches(text) || (DEFAULTED_NAME.matches(text) && !reads_as_words(text.trim_matches(['[', ']'])))
}

fn has_only_a_type_and_name(tag: &str, value: &str, language: Language) -> bool {
    let without_direction = value.split_once(' ').filter(|(direction, _)| DIRECTION.matches(direction)).map_or(value, |(_, named)| named.trim_start());
    let (type_text, after_type) = type_and_rest(without_direction);
    let Some(rest) = after_type.filter(|_| !reads_as_words(type_text)) else {
        return !reads_as_words(type_text);
    };
    let may_be_named = NAMING_TAGS.contains(&tag);
    if tag == "template" && TYPE_PARAMETERS.matches(rest) {
        return true;
    }
    if rest.is_empty() || (may_be_named && is_name(rest)) {
        return true;
    }
    if language != Language::Php || value.starts_with('{') {
        return false;
    }
    let named = after_bare_type(rest);
    let variable = named.trim_start_matches('&').trim_start_matches("...");
    named.is_empty() || (may_be_named && variable.starts_with('$') && is_name(variable))
}

fn is_bare_tag(tagged: &str, language: Language) -> bool {
    let tag_end = tagged.find(|letter: char| !letter.is_ascii_alphanumeric()).unwrap_or(tagged.len());
    let (tag, value) = (&tagged[..tag_end], tagged[tag_end..].trim());
    if tag == "import" {
        return IMPORT.matches(value);
    }
    if MODIFIER_TAGS.contains(&tag) {
        let (type_text, rest) = type_and_rest(value);
        return rest.is_none_or(str::is_empty) && (type_text.is_empty() || MODIFIERS_WITH_A_TYPE.contains(&tag)) && !reads_as_words(type_text);
    }
    (TYPED_TAGS.contains(&tag) || NAMED_TAGS.contains(&tag)) && has_only_a_type_and_name(tag, value, language)
}

fn next_tag_start(tagged: &str) -> Option<usize> {
    let mut depth = 0_i64;
    let mut starts = tagged.bytes().enumerate().filter(|(index, byte)| {
        depth += i64::from(*byte == b'{') - i64::from(*byte == b'}');
        depth == 0 && *byte == b' ' && tagged[*index + 1..].starts_with('@')
    });
    starts.next().map(|(index, _)| index)
}

fn doc_words(line: &str) -> &str {
    let without_opening = line.strip_prefix("/**").unwrap_or(line).trim_start();
    let body = without_opening.strip_prefix('*').filter(|_| !without_opening.starts_with("*/")).unwrap_or(without_opening);
    body.strip_suffix("*/").unwrap_or(body).trim()
}

fn depth_after(words: &str, depth: usize) -> usize {
    words.bytes().fold(depth, |open, byte| match byte {
        b'{' => open + 1,
        b'}' => open.saturating_sub(1),
        _ => open,
    })
}

pub fn type_lines(lines: &[RunLine], language: Language) -> Vec<bool> {
    let mut depth = 0;
    let judged = lines.iter().map(|line| {
        let words = doc_words(line.text);
        let is_in_a_type = depth > 0 && line.is_in_doc_block;
        let opens_a_type = line.is_in_doc_block && words.starts_with('@') && is_doc_tag_line(line.text, language);
        depth = if is_in_a_type || opens_a_type { depth_after(words, depth) } else { 0 };
        let name = words.rsplit_once('}').map_or("", |(_, name)| name.trim());
        is_in_a_type && !reads_as_words(words) && (depth > 0 || is_name(name))
    });
    judged.collect()
}

pub fn is_doc_tag_line(line: &str, language: Language) -> bool {
    if line == "/**" || line == "*/" {
        return true;
    }
    let mut rest = doc_words(line);
    for _ in 0..MAX_TAGS_PER_LINE {
        let Some(tagged) = rest.strip_prefix('@') else {
            return false;
        };
        let tag_end = next_tag_start(tagged).unwrap_or(tagged.len());
        if !is_bare_tag(&tagged[..tag_end], language) {
            return false;
        }
        rest = tagged[tag_end..].trim_start();
        if rest.is_empty() {
            return true;
        }
    }
    false
}
