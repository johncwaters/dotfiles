use crate::pattern::Pattern;

static DIRECTIVE: Pattern = Pattern::new(concat!(
    r"@ts-(?:ignore|expect-error|nocheck)\b|\b(?:eslint|oxlint|tslint)-disable\b|\beslint\s+[\w/@-]+\s*:\s*(?:off|0)\b|\b(?:biome|deno-lint)-ignore\b",
    r"|#\s*noqa\b|#\s*(?:type|pyright|ty):\s*ignore\b|\bpylint:\s*disable\b|//\s*nolint\b|\bshellcheck\s+disable=|\brubocop:\s*disable\b",
    r"|@(?:file:)?Suppress(?:Warnings)?\b|#!?\[(?:cfg_attr\([^\]]{0,200}?,\s*)?(?:allow|expect)\(|#\[ignore\b",
    r"|\bsuppress\(\s*(?:Base)?Exception\s*[,)]|#pragma\s+warning\s+disable\b",
));

pub fn directives_in(code_and_comments: &str) -> Vec<usize> {
    DIRECTIVE.ranges_in(code_and_comments).into_iter().map(|found| found.end - 1).collect()
}
