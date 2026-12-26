mod cases;
mod samples;
mod snapshots;

use crate::file_kind::FileKind;
use crate::language::Language::{C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Php, Python, Ruby, Rust, Scala, Swift, Tsx, TypeScript};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::running_program::may_hold_tests;
use crate::source::masked::MaskedText;
use cases::cases_in;
use snapshots::snapshots_in;

pub const UNIT_TESTS: Rule = Rule {
    id: "no-unit-tests",
    stage: Stage::Write,
    counting: Counting::NetGrowthOfUndrivenTests,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "unit test or snapshot", many: "unit tests or snapshots" },
    why: "a test of one function restates its code, pins its details or mocks what it calls, \
          so it catches nothing and every later change has to pay for it",
    instead: "run the change and the tests that are there, and add no test; \
              only a bug you fixed, or a promise other code relies on whose break would be silent, earns one: \
              put it in the test that already covers that behavior, or in a file that starts the program, a browser, a server or a real client and checks what comes out; \
              in place of a snapshot assert the few values that matter",
    checks: &[Check::Text { languages: &[TypeScript, Tsx, Python, Rust, Go, Java, Kotlin, Scala, Groovy, CSharp, Swift, Dart, Php, Ruby, GdScript, C], offsets: unit_tests_and_snapshots }],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

fn unit_tests_and_snapshots(masked: &MaskedText) -> Vec<usize> {
    if !may_hold_tests(masked.file_kinds, masked.language, masked.text) {
        return Vec::new();
    }
    let unit_tests = if masked.file_kinds.include(FileKind::DrivesTheProgram) { Vec::new() } else { cases_in(masked) };
    let mut offsets = [unit_tests, snapshots_in(masked)].concat();
    offsets.sort_unstable();
    offsets
}
