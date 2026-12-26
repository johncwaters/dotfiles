mod directives;
mod empty_catches;
mod samples;
mod skipped_tests;

use crate::file_kind::FileKind;
use crate::language::Language::{
    C, CSharp, Css, Dart, GdScript, Go, Groovy, HashText, Java, Kotlin, NestedCss, Perl, Php, Python, Ruby, Rust, Scala, Shell, SlashText, Swift, Terraform, Tsx, TypeScript,
};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::source::masked::MaskedText;
use directives::directives_in;
use empty_catches::empty_catches_in;
use skipped_tests::skipped_tests_in;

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
    checks: &[Check::Text {
        languages: &[TypeScript, Tsx, Python, Rust, Go, Java, C, CSharp, Swift, Kotlin, Scala, Dart, Php, Groovy, GdScript, Shell, Ruby, Perl, SlashText, HashText, Terraform, Css, NestedCss],
        offsets: suppressions_in,
    }],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

fn suppressions_in(masked: &MaskedText) -> Vec<usize> {
    let code_and_comments = masked.code_and_comments();
    let skipped_tests = if masked.file_kinds.include(FileKind::Test) { skipped_tests_in(&code_and_comments, &masked.code) } else { Vec::new() };
    let mut offsets = directives_in(&code_and_comments, masked.language);
    offsets.extend(skipped_tests);
    offsets.extend(empty_catches_in(masked));
    offsets.sort_unstable();
    offsets
}
