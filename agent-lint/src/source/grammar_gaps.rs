use super::lexer;
use super::syntax::SyntaxTree;
use crate::language::Language::TypeScript;
use crate::pattern::Pattern;
use crate::text::ranges_contain_offset;
use std::ops::Range;

const FILL: u8 = b'_';
const IMPORT_KEYWORD_LEN: usize = "import".len();

static MODULE_OF_A_QUALIFIED_TYPE: Pattern = Pattern::new(r#"(?<=\bimport)\(\s*(?:"[^"\n]*"|'[^'\n]*')\s*\)(?=\s*\.\s*[\w$.]+\s*[<\[])"#);

static TERNARY_BEFORE_A_FRACTION: Pattern = Pattern::new(r"(?<=\?)\.(?=\d)");

fn stray_ampersands(tree: &SyntaxTree) -> Vec<usize> {
    let misread = tree.places().filter(|place| place.kind() == "ERROR" && place.text().starts_with('&'));
    misread.flat_map(|place| place.text().match_indices('&').map(move |(index, _)| place.start() + index)).collect()
}

fn has_comparison_over_import(tree: &SyntaxTree) -> bool {
    tree.places().any(|place| place.kind() == "binary_expression" && matches!(place.operator(), Some("<" | ">")) && place.text().contains("import("))
}

fn verified_import_module_ranges(text: &str) -> Vec<Range<usize>> {
    let candidates = MODULE_OF_A_QUALIFIED_TYPE.ranges_in(text);
    if candidates.is_empty() {
        return Vec::new();
    }
    let spans = lexer::spans_in(text, TypeScript);
    let all_ranges: Vec<Range<usize>> = spans.iter().map(|span| span.range.clone()).collect();
    let string_ranges: Vec<Range<usize>> = spans.iter().filter(|span| !span.is_comment).map(|span| span.range.clone()).collect();
    candidates
        .into_iter()
        .filter(|found| {
            let import_start = found.start.saturating_sub(IMPORT_KEYWORD_LEN);
            if ranges_contain_offset(&all_ranges, import_start) || ranges_contain_offset(&all_ranges, found.start) || ranges_contain_offset(&all_ranges, found.end - 1) {
                return false;
            }
            let inner = &text[found.start + 1..found.end - 1];
            let trimmed_start = found.start + 1 + (inner.len() - inner.trim_start().len());
            let trimmed_end = found.start + 1 + inner.trim_end().len();
            let index = string_ranges.partition_point(|range| range.start < trimmed_start);
            string_ranges.get(index).is_some_and(|range| range.start == trimmed_start && range.end == trimmed_end)
        })
        .collect()
}

pub fn text_the_grammar_reads(tree: &SyntaxTree) -> Option<String> {
    let is_broken = tree.is_broken();
    let has_import = tree.text.contains("import(");
    let needs_import_repair = has_import && (is_broken || has_comparison_over_import(tree));
    if !is_broken && !needs_import_repair {
        return None;
    }
    let mut readable = tree.text.as_bytes().to_vec();
    let modules = if needs_import_repair { verified_import_module_ranges(tree.text) } else { Vec::new() };
    let fractions = if is_broken { TERNARY_BEFORE_A_FRACTION.ranges_in(tree.text) } else { Vec::new() };
    let ampersands = if is_broken { stray_ampersands(tree) } else { Vec::new() };
    for offset in modules.into_iter().chain(fractions).flatten().chain(ampersands) {
        readable[offset] = FILL;
    }
    String::from_utf8(readable).ok().filter(|filled| filled != tree.text)
}
