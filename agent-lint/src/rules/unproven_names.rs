use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

const UNUSED_IN_SCRIPTS: &[&str] = &["eslint(no-unused-vars)", "eslint(no-unused-private-class-members)", "eslint(no-unused-labels)", "eslint(no-unassigned-vars)"];

pub const UNUSED_NAMES: Rule = Rule {
    id: "no-unused-names",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "name nothing uses", many: "names nothing uses" },
    why: "a reader looks for what it is for, and a value meant to be used and forgotten looks just the same",
    instead: "use it in your next edit, or delete it; a loop that needs no item counts with _",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, UNUSED_IN_SCRIPTS).after_the_edit()), Check::Linter(Linted::by(Linter::Ruff, &["B007", "F401", "F811", "F841", "F842"]).after_the_edit())],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx], refused: "import { hide, show } from './deck';\n\nshow();", write: "import { show } from './deck';\n\nshow();" },
        Rewrite { languages: &[Python], refused: "import json\nimport os\n\nprint(json.dumps([]))", write: "import json\n\nprint(json.dumps([]))" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "export function titleOf(card: { title: string }): string {\n  return card.title;\n}" },
        Passing { languages: &[Python], code: "for _ in range(3):\n    print(\"card\")" },
    ],
};

pub const UNDEFINED_NAMES: Rule = Rule {
    id: "no-undefined-names",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "name nothing defines", many: "names nothing defines" },
    why: "the line raises NameError the first time it runs, which may be in production",
    instead: "import or define the name in your next edit, or fix its spelling",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["F405", "F821", "F822", "F823"]).after_the_edit())],
    rewrites: &[Rewrite { languages: &[Python], refused: "print(json.dumps([]))", write: "import json\n\nprint(json.dumps([]))" }],
    passing: &[Passing { languages: &[Python], code: "from __future__ import annotations\n\n\nclass Deck:\n    def copy(self) -> Deck:\n        return Deck()" }],
};
