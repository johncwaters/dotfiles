use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const VAR: Rule = Rule {
    id: "no-var",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "`var`", many: "`var`s" },
    why: "a var lives in the whole function, so it can be read before it is set and outside the block that made it",
    instead: "declare it with const, or with let where it changes, in the block that uses it",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-var)"])), Check::Linter(Linted::second_reading_by(Linter::Oxlint, &["eslint(block-scoped-var)"]))],
    rewrites: &[Rewrite { languages: &[TypeScript, Tsx], refused: "var total = priceOf(cart);", write: "const total = priceOf(cart);" }],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "let total = 0;\nfor (const item of cart) total += item.price;" }],
};

pub const SHARED_DECLARATIONS: Rule = Rule {
    id: "one-value-per-declaration",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "declaration that sets several values", many: "declarations that set several values" },
    why: "the second value hides at the end of a line, and a diff that touches one touches both",
    instead: "give each value its own const or let",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, &["eslint(one-var)"]))],
    rewrites: &[Rewrite { languages: &[TypeScript, Tsx], refused: "const width = 40, height = 20;", write: "const width = 40;\nconst height = 20;" }],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "const { width, height } = area;" }],
};

pub const GLOBAL_STATEMENTS: Rule = Rule {
    id: "no-global",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "`global` statement", many: "`global` statements" },
    why: "any function can change the value at any time, so no caller can tell what a call depends on or leaves behind",
    instead: "return the new value, or keep it on an object that the callers pass around",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["PLW0603"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "total = 0\n\ndef add(price: int) -> None:\n    global total\n    total += price",
        write: "@dataclass\nclass Cart:\n    total: int = 0\n\n    def add(self, price: int) -> None:\n        self.total += price",
    }],
    passing: &[Passing { languages: &[Python], code: "PRICES = {\"card\": 3}\n\ndef price_of(kind: str) -> int:\n    return PRICES[kind]" }],
};
