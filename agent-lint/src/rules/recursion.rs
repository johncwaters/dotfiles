mod cycles;
mod dart;
mod dart_calls;
mod dart_scopes;
mod go;
mod go_names;
mod own_type;
mod reaches;
mod rust;
mod rust_names;
mod rust_shadows;
mod rust_types;
mod samples;
mod script_names;
mod scripts;

use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Go, Rust, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Rule, Stage};

pub const RECURSION: Rule = Rule {
    id: "no-recursion",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "recursive call", many: "recursive calls" },
    why: "the depth is set by the input, so one deep value overflows the call stack, and nothing in the function shows a bound",
    instead: "loop with an explicit stack: push the first item, pop one per turn, push what it leads to",
    checks: &[
        Check::TreeReports { languages: &[TypeScript, Tsx], reports: |tree| scripts::recursion_in_scripts(tree) },
        Check::TreeReports { languages: &[Go], reports: |tree| go::recursion_in_go(tree) },
        Check::TreeReports { languages: &[Rust], reports: |tree| rust::recursion_in_rust(tree) },
        Check::TextReports { languages: &[Dart], reports: dart::recursion_in_dart },
        Check::Linter(Linted::by(Linter::PythonScopes, &["house(no-recursion)"])),
    ],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};
