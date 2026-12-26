use super::endless_loops::is_a_loop;
use crate::file_kind::FileKind;
use crate::language::Language::{Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const CONSTANT_CONDITIONS: Rule = Rule {
    id: "no-constant-conditions",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "condition that never changes", many: "conditions that never change" },
    why: "one of the two branches can never run, so a reader follows a choice that is not there",
    instead: "test the value that decides, or delete the branch that cannot run",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-constant-condition)"]).on_lines(|line| !is_a_loop(line)))],
    rewrites: &[Rewrite { languages: &[TypeScript, Tsx], refused: "if (false) show(card);", write: "if (card.isVisible) show(card);" }],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "const label = isPaid ? 'Paid' : 'Open';" }],
};
