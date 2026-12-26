use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::{first_word_of, floor_boundary, is_word_byte};

const MAX_BINDING_BYTES: usize = 500;
const LANGUAGES_WITH_CATCH: [Language; 8] = [Language::TypeScript, Language::Tsx, Language::Dart, Language::Kotlin, Language::Swift, Language::Java, Language::CSharp, Language::Scala];

static CATCH_OPENING: Pattern = Pattern::new(r"^\s*(?:on\s+[\w.<>]+\s*(?=\{)|(?:on\s+[\w.<>]+\s+)?catch\b\s*)");
static EMPTY_BLOCK: Pattern = Pattern::new(r"^\s*\{[\s;]*\}");
static EMPTY_PROMISE_CATCH: Pattern = Pattern::new(concat!(
    r"\.catch\s*(?:\?\.\s*)?(?:<[^()]{0,80}>\s*)?\(\s*(?:\(\s*){0,3}",
    r"(?:(?:async\s*)?(?:\([^()]*\)(?:\s*:[^=]{0,80})?|[\w$]+)\s*=>\s*(?:\{(?:\s|;|\breturn\b)*\}|undefined\b|void\s+0\b)",
    r"|(?:async\s+)?function\b[^(){}]*\([^()]*\)\s*(?::[^{]{0,80})?\{(?:\s|;|\breturn\b)*\}|noop\b)",
    r"(?:\s*\)(?:\s*as\b[^;{}]{0,80}?)?){0,3}\s*,?\s*\)",
));

fn opens_a_guarded_block(before_brace: &str) -> bool {
    let before = before_brace.trim_end();
    let word_start = before.bytes().rposition(|byte| !is_word_byte(byte)).map_or(0, |index| index + 1);
    matches!(first_word_of(&before[word_start..]), "try" | "do") && !before[..word_start].ends_with(['$', '.'])
}

fn end_of_binding(after_catch: &str) -> Option<usize> {
    if !after_catch.starts_with('(') {
        return Some(0);
    }
    let mut depth = 0_usize;
    for (index, byte) in after_catch[..floor_boundary(after_catch, MAX_BINDING_BYTES)].bytes().enumerate() {
        depth = match byte {
            b'(' => depth + 1,
            b')' => depth - 1,
            _ => depth,
        };
        if depth == 0 {
            return Some(index + 1);
        }
    }
    None
}

fn empty_handler_after(code: &str, block_end: usize) -> Option<usize> {
    let opening_end = block_end + CATCH_OPENING.first_in(&code[block_end..])?.end;
    let binding_end = opening_end + end_of_binding(&code[opening_end..])?;
    EMPTY_BLOCK.matches(&code[binding_end..]).then_some(opening_end - 1)
}

fn empty_catch_blocks_in(code: &str) -> Vec<usize> {
    let mut open_blocks = Vec::new();
    let mut found = Vec::new();
    for (index, byte) in code.bytes().enumerate() {
        match byte {
            b'{' => open_blocks.push(opens_a_guarded_block(&code[..index])),
            b'}' if open_blocks.pop() == Some(true) => found.extend(empty_handler_after(code, index + 1)),
            _ => {}
        }
    }
    found
}

pub fn empty_catches_in(masked: &MaskedText) -> Vec<usize> {
    let code = masked.code.as_str();
    if !LANGUAGES_WITH_CATCH.contains(&masked.language) || !(code.contains("catch") || code.contains("on ")) {
        return Vec::new();
    }
    let promise_catches = EMPTY_PROMISE_CATCH.ranges_in(code).into_iter().map(|call| call.start + 1);
    empty_catch_blocks_in(code).into_iter().chain(promise_catches).collect()
}
