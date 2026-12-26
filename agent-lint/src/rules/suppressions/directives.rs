use crate::language::Language;
use crate::pattern::Pattern;

static DIRECTIVE: Pattern = Pattern::new(concat!(
    r"@ts-(?:ignore|expect-error|nocheck)\b|\b(?:eslint|oxlint|tslint|stylelint)-disable\b|\beslint\s+[\w/@-]+\s*:\s*(?:off|0)\b|\b(?:biome|deno-lint)-ignore\b",
    r"|(?i:#[ \t]*(?:(?:ruff|flake8):[ \t]*)?noqa\b)|#[ \t]*(?:type|pyright|ty):[ \t]*ignore\b|\bpylint:[ \t]*disable\b|//[ \t]*nolint\b|\bshellcheck[ \t]+disable=|\brubocop:[ \t]*disable\b",
    r"|@(?:file:)?Suppress(?:Warnings)?\b|#!?\[(?:cfg_attr\([^\]]{0,200}?,\s*)?(?:allow|expect)\(|#\[ignore\b",
    r"|\bsuppress\(\s*(?:Base)?Exception\s*[,)]|#pragma\s+warning\s+disable\b",
));
static DART_DIRECTIVE: Pattern = Pattern::new(r"//[ \t]*ignore(?:_for_file)?:[ \t]*[A-Za-z0-9_=]+");

pub fn directives_in(code_and_comments: &str, language: Language) -> Vec<usize> {
    let mut offsets: Vec<usize> = DIRECTIVE.ranges_in(code_and_comments).into_iter().map(|found| found.end - 1).collect();
    if language == Language::Dart {
        offsets.extend(DART_DIRECTIVE.ranges_in(code_and_comments).into_iter().map(|found| found.end - 1));
    }
    offsets
}
