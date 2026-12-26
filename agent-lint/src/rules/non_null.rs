use crate::file_kind::FileKind;
use crate::language::Language::{Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const NON_NULL_ASSERTIONS: Rule = Rule {
    id: "no-non-null-assertions",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "non-null `!`", many: "non-null `!`s" },
    why: "it tells the type checker to stop asking, so the day the value is missing the program fails somewhere else",
    instead: "check the value and return or throw where it is missing, or give it a default with ??",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, &["typescript(no-non-null-assertion)"]))],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript],
            refused: "const card = cards.find((held) => held.id === id)!;\nshow(card.title);",
            write: "const card = cards.find((held) => held.id === id);\nif (!card) throw new Error(`no card ${id}`);\nshow(card.title);",
        },
        Rewrite {
            languages: &[Tsx],
            refused: "const root = createRoot(document.getElementById('root')!);",
            write: "const container = document.getElementById('root');\nif (!container) throw new Error('the page has no root');\nconst root = createRoot(container);",
        },
    ],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "if (!card || card.id !== id) show(card?.title ?? 'Untitled');" }],
};
