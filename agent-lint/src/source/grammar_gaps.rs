use super::syntax::SyntaxTree;
use crate::pattern::Pattern;

const FILL: u8 = b'_';

static MODULE_OF_A_GENERIC_TYPE: Pattern = Pattern::new(r#"(?<=\bimport)\(\s*(?:"[^"\n]*"|'[^'\n]*')\s*\)(?=\s*\.\s*[\w$.]+\s*<)"#);

static TERNARY_BEFORE_A_FRACTION: Pattern = Pattern::new(r"(?<=\?)\.(?=\d)");

fn stray_ampersands(tree: &SyntaxTree) -> Vec<usize> {
    let misread = tree.places().filter(|place| place.kind() == "ERROR" && place.text().starts_with('&'));
    misread.flat_map(|place| place.text().match_indices('&').map(move |(index, _)| place.start() + index)).collect()
}

pub fn text_the_grammar_reads(tree: &SyntaxTree) -> Option<String> {
    if !tree.is_broken() {
        return None;
    }
    let mut readable = tree.text.as_bytes().to_vec();
    let modules = if tree.text.contains("import(") { MODULE_OF_A_GENERIC_TYPE.ranges_in(tree.text) } else { Vec::new() };
    let fractions = TERNARY_BEFORE_A_FRACTION.ranges_in(tree.text);
    for offset in modules.into_iter().chain(fractions).flatten().chain(stray_ampersands(tree)) {
        readable[offset] = FILL;
    }
    String::from_utf8(readable).ok().filter(|filled| filled != tree.text)
}
