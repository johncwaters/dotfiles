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
use crate::source::syntax::SyntaxTree;
use directives::directives_in;
use empty_catches::{empty_catches_in, noop_handlers_in_python, noop_handlers_in_rust, noop_handlers_in_script};
use skipped_tests::skipped_tests_in;
use std::collections::BTreeSet;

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

fn suppressions_in_tree(tree: &SyntaxTree, language: Language) -> Vec<usize> {
    let masked = tree.masked_text(language);
    let mut offsets: BTreeSet<usize> = match language {
        TypeScript | Tsx if !tree.is_broken() => directives_and_skipped(&masked).into_iter().collect(),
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
