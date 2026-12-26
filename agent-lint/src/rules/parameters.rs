use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const OVERWRITTEN_PARAMETERS: Rule = Rule {
    id: "no-overwritten-parameters",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "overwritten parameter", many: "overwritten parameters" },
    why: "the name stops meaning what the caller passed, so a reader has to find every overwrite to know what a line works on",
    instead: "give the new value its own name, or put the default in the signature",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-param-reassign)"])), Check::Linter(Linted::by(Linter::PythonScopes, &["house(no-param-reassign)"]))],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "function send(title) {\n  title = title.trim();\n  post(title);\n}",
            write: "function send(title) {\n  const trimmedTitle = title.trim();\n  post(trimmedTitle);\n}",
        },
        Rewrite {
            languages: &[Python],
            refused: "def send(title: str) -> None:\n    title = title.strip()\n    post(title)",
            write: "def send(title: str) -> None:\n    trimmed_title = title.strip()\n    post(trimmed_title)",
        },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "function rename(card, title) {\n  card.title = title;\n}" },
        Passing { languages: &[Python], code: "def rename(card: Card, title: str) -> None:\n    card.title = title" },
    ],
};
