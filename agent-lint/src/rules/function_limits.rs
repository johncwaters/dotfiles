mod dart;
mod rust;
mod rust_lines;
mod samples;

use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Rust};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Report, Rule, Stage};

pub const FUNCTION_LIMITS: Rule = Rule {
    id: "function-limits",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "step past a function limit", many: "steps past a function limit" },
    why: "a function that long, deep or branched does several jobs, and a reader has to hold all of it to change one",
    instead: "move a step that has its own name and few inputs into its own function, return early, or replace branches with a map; \
              pass a struct where the parameters belong together; \
              a function already past a limit may be edited as long as it does not grow",
    checks: &[
        Check::TreeReports { languages: &[Rust], reports: |tree| rust::excesses_in_rust(tree) },
        Check::TextReports { languages: &[Dart], reports: dart::excesses_in_dart },
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(max-params)", "eslint(max-depth)", "eslint(complexity)"]).measured()),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(max-lines-per-function)"]).measured().except_in(&MAY_HOLD_LONG_FUNCTIONS)),
        Check::Linter(Linted::by(Linter::Ruff, &["C901", "PLR0912", "PLR0913", "PLR1702"]).measured()),
        Check::Linter(Linted::by(Linter::Ruff, &["PLR0915"]).measured().except_in(&MAY_HOLD_LONG_FUNCTIONS)),
        Check::Linter(Linted::second_reading_by(Linter::Clippy, &["clippy::too_many_arguments", "clippy::excessive_nesting", "clippy::cognitive_complexity"]).measured().at_the_commit()),
        Check::Linter(Linted::second_reading_by(Linter::Clippy, &["clippy::too_many_lines"]).measured().except_in(&MAY_HOLD_LONG_FUNCTIONS).at_the_commit()),
    ],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

struct Limit {
    max: usize,
    unit: &'static str,
}

const MAY_HOLD_LONG_FUNCTIONS: [FileKind; 2] = [FileKind::Test, FileKind::Migration];
const LINES: Limit = Limit { max: 60, unit: "lines" };
const PARAMETERS: Limit = Limit { max: 5, unit: "parameters" };
const NESTED_BLOCKS: Limit = Limit { max: 4, unit: "nested blocks" };
const COMPLEXITY: Limit = Limit { max: 15, unit: "branches (complexity)" };

impl Limit {
    fn excess_of(&self, function_name: &str, measured: usize) -> Option<Report> {
        let count = measured.checked_sub(self.max).filter(|excess| *excess > 0)?;
        Some(Report { count, shown: format!("{function_name} has {measured} {}, the limit is {}", self.unit, self.max) })
    }
}
