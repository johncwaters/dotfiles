use crate::text::first_word_of;

const C_WORDS: [&str; 26] = [
    "typedef", "struct", "static", "extern", "const", "unsigned", "signed", "int", "void", "char", "enum", "union", "long", "short", "float", "double", "return", "if", "else", "for", "while", "do",
    "switch", "case", "goto", "inline",
];
const C_PUNCTUATION: [char; 14] = [';', '{', '}', '(', ')', '#', '=', '<', '>', '"', '&', '*', '[', ']'];
const MIN_PROSE_WORDS: usize = 3;

pub fn is_prose_in_c(line: &str) -> bool {
    let code = line.trim_start_matches(['/', '*']).trim_end_matches("*/").trim();
    let is_nested_comment = code.starts_with("//") || code.starts_with("/*") || code.contains(" // ") || code.contains(" /* ");
    let reads_as_words = code.split_whitespace().count() >= MIN_PROSE_WORDS && !code.contains(C_PUNCTUATION) && !C_WORDS.contains(&first_word_of(code));
    is_nested_comment || reads_as_words
}
