mod directives;
mod empty_catches;
mod samples;
mod skipped_tests;

use crate::file_kind::FileKind;
use crate::language::Language::{
    self, C, CSharp, Css, Dart, GdScript, Go, Groovy, HashText, Java, Kotlin, NestedCss, Perl, Php, Python, Ruby, Rust, Scala, Shell, SlashText, Swift, Terraform, Tsx, TypeScript,
};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};
use directives::directives_in;
use empty_catches::{empty_catches_in, noop_handlers_in_python, noop_handlers_in_rust, noop_handlers_in_script};
use skipped_tests::skipped_tests_in;
use std::collections::BTreeSet;
use std::ops::Range;

const QUOTE_MACROS: [&str; 4] = ["quote", "quote_spanned", "parse_quote", "parse_quote_spanned"];

pub const SUPPRESSIONS: Rule = Rule {
    id: "no-suppressions",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[],
    counted: Counted { one: "silenced check, empty catch, or focused or skipped test", many: "silenced checks, empty catches, or focused or skipped tests" },
    why: "the failure it hides is still there, and the next reader sees a check that passed",
    instead: concat!(
        "find the cause of the lint, type, or test failure and fix it, and handle, report, or rethrow a caught error; ",
        "blocked by a real defect upstream, change how the code uses the dependency, or stop and report it, since no link or reason excuses a suppression"
    ),
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: |tree| suppressions_in_tree(tree, TypeScript) },
        Check::Tree { languages: &[Python], offsets: |tree| suppressions_in_tree(tree, Python) },
        Check::Tree { languages: &[Rust], offsets: |tree| suppressions_in_tree(tree, Rust) },
        Check::Text {
            languages: &[Go, Java, C, CSharp, Swift, Kotlin, Scala, Dart, Php, Groovy, GdScript, Shell, Ruby, Perl, SlashText, HashText, Terraform, Css, NestedCss],
            offsets: suppressions_in,
        },
    ],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

fn directives_and_skipped(masked: &MaskedText) -> Vec<usize> {
    let code_and_comments = masked.code_and_comments();
    let skipped_tests = if masked.file_kinds.include(FileKind::Test) { skipped_tests_in(&code_and_comments, &masked.code) } else { Vec::new() };
    let mut offsets = directives_in(&code_and_comments, masked.language);
    offsets.extend(skipped_tests);
    offsets
}

fn suppressions_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = directives_and_skipped(masked);
    offsets.extend(empty_catches_in(masked));
    offsets.sort_unstable();
    offsets
}

fn quote_macro_ranges(tree: &SyntaxTree) -> Vec<Range<usize>> {
    if tree.is_broken() {
        return Vec::new();
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for place in tree.places().filter(|node| node.kind() == "macro_invocation") {
        let Some(macro_name) = place.field("macro").map(Place::text) else {
            continue;
        };
        let short = macro_name.rsplit("::").next().unwrap_or(macro_name);
        if !QUOTE_MACROS.contains(&short) {
            continue;
        }
        let Some(tokens) = place.children().find(|child| child.kind() == "token_tree") else {
            continue;
        };
        let range = tokens.range();
        if ranges.last().is_none_or(|earlier| earlier.end <= range.start) {
            ranges.push(range);
        }
    }
    ranges
}

fn is_in_any_range(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
}

fn is_in_code_not_comment(masked: &MaskedText, offset: usize) -> bool {
    masked.code.as_bytes().get(offset).is_some_and(|byte| !byte.is_ascii_whitespace())
}

fn suppressions_in_tree(tree: &SyntaxTree, language: Language) -> Vec<usize> {
    let masked = tree.masked_text(language);
    let mut offsets: BTreeSet<usize> = match language {
        TypeScript | Tsx if !tree.is_broken() => directives_and_skipped(&masked).into_iter().collect(),
        Rust => {
            let quoted = quote_macro_ranges(tree);
            let code_and_comments = masked.code_and_comments();
            let skipped_tests = if masked.file_kinds.include(FileKind::Test) { skipped_tests_in(&code_and_comments, &masked.code) } else { Vec::new() };
            let directives = directives_in(&code_and_comments, masked.language).into_iter().filter(|offset| !(is_in_any_range(&quoted, *offset) && is_in_code_not_comment(&masked, *offset)));
            directives.chain(skipped_tests).chain(empty_catches_in(&masked)).collect()
        }
        _ => suppressions_in(&masked).into_iter().collect(),
    };
    match language {
        TypeScript | Tsx => offsets.extend(noop_handlers_in_script(tree)),
        Python => offsets.extend(noop_handlers_in_python(tree)),
        Rust => offsets.extend(noop_handlers_in_rust(tree)),
        _ => {}
    }
    offsets.into_iter().collect()
}
