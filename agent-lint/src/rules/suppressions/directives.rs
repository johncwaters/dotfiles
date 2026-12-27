use crate::language::Language;
use crate::pattern::Pattern;
use std::ops::Range;

static DIRECTIVE: Pattern = Pattern::new(concat!(
    r"@ts-(?:ignore|expect-error|nocheck)\b|\b(?:eslint|oxlint|tslint|stylelint)-disable\b|\beslint\s+[\w/@-]+\s*:\s*(?:off|0)\b|\b(?:biome|deno-lint)-ignore\b",
    r"|\b(?:istanbul|v8|c8)\s+ignore\b",
    r"|(?i:#[ \t]*(?:(?:ruff|flake8):[ \t]*)?noqa\b)|#[ \t]*(?:type|pyright|ty):[ \t]*ignore\b|\bpylint:[ \t]*disable\b|//[ \t]*nolint\b|\bshellcheck[ \t]+disable=|\brubocop:[ \t]*disable\b",
    r"|\bswiftlint:disable(?::(?:next|this|previous))?\b|\bktlint-disable\b|(?i:\bphpcs:(?:ignore(?:file)?|disable)\b)|(?i:@phpstan-ignore(?:-next-line|-line)?\b|@psalm-suppress\b)",
    r"|@(?:file:)?Suppress(?:Warnings)?\b|#!?\[(?:cfg_attr\([^\]]{0,200}?,\s*)?(?:allow|expect)\(|#\[ignore\b",
    r"|\bsuppress\(\s*(?:Base)?Exception\s*[,)]|#pragma\s+warning\s+disable\b",
));
static DART_DIRECTIVE: Pattern = Pattern::new(r"//[ \t]*ignore(?:_for_file)?:[ \t]*[A-Za-z0-9_=]+");
static CSHARP_SUPPRESS_ATTR: Pattern = Pattern::new(r"(?:^|[\[:,.\s@])SuppressMessage(?:Attribute)?\s*\(");

fn csharp_bracket_spans(code: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut depth = 0_usize;
    let mut outer_start = 0_usize;
    for (index, byte) in code.bytes().enumerate() {
        if byte == b'[' {
            if depth == 0 {
                outer_start = index;
            }
            depth += 1;
            continue;
        }
        if byte == b']' && depth > 0 {
            depth -= 1;
            if depth == 0 {
                spans.push(outer_start..index);
            }
        }
    }
    spans
}

fn csharp_suppress_offsets(code: &str) -> Vec<usize> {
    if !code.contains("SuppressMessage") {
        return Vec::new();
    }
    let spans = csharp_bracket_spans(code);
    if spans.is_empty() {
        return Vec::new();
    }
    CSHARP_SUPPRESS_ATTR
        .ranges_in(code)
        .into_iter()
        .filter(|found| {
            let index = spans.partition_point(|span| span.end <= found.start);
            spans.get(index).is_some_and(|span| span.start <= found.start)
        })
        .map(|found| found.end - 1)
        .collect()
}

pub fn directives_in(code_and_comments: &str, language: Language) -> Vec<usize> {
    let mut offsets: Vec<usize> = DIRECTIVE.ranges_in(code_and_comments).into_iter().map(|found| found.end - 1).collect();
    if language == Language::Dart {
        offsets.extend(DART_DIRECTIVE.ranges_in(code_and_comments).into_iter().map(|found| found.end - 1));
    }
    if language == Language::CSharp {
        offsets.extend(csharp_suppress_offsets(code_and_comments));
    }
    offsets
}
