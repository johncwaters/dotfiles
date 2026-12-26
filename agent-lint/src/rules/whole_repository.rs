use crate::file_kind::FileKind;
use crate::language::Language::{Python, Rust, Shell, Tsx, TypeScript};
use crate::linters::reports::UNPARSED_CODE;
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const REPOSITORY_RULES: Rule = Rule {
    id: "follow-the-repository-rules",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "break of a rule this repository sets", many: "breaks of rules this repository sets" },
    why: "the repository turned this rule on in its own linter config, and its CI holds every change to it",
    instead: "fix what the note under each line names, and leave the linter config as it is",
    checks: &[Check::Linter(Linted::by(Linter::Biome, &[""]).after_the_edit()), Check::Linter(Linted::by(Linter::RepositoryRuff, &[""]).after_the_edit())],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx], refused: "export const isSame = left == right;", write: "export const isSame = left === right;" },
        Rewrite { languages: &[Python], refused: "import os, sys\n\nprint(os.name, sys.platform)", write: "import os\nimport sys\n\nprint(os.name, sys.platform)" },
    ],
    passing: &[],
};

pub const IMPORT_CIRCLES: Rule = Rule {
    id: "no-import-circles",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "import that closes a circle", many: "imports that close a circle" },
    why: "which file runs first depends on who is imported first, so a name can still be undefined when it is read",
    instead: "move what the files share into a file that imports none of them; an import type is erased and closes no circle",
    checks: &[Check::Linter(Linted::by(Linter::ImportCircles, &["house(no-import-circle)"]).after_the_edit())],
    rewrites: &[Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "import { deck } from './deck';\n\nexport const card = { in: deck };",
        write: "import { table } from './table';\n\nexport const card = { on: table };",
    }],
    passing: &[Passing { languages: &[TypeScript], code: "import type { Deck } from './deck';\n\nexport type Card = { in: Deck };" }],
};

pub const IGNORED_RESULTS: Rule = Rule {
    id: "no-ignored-results",
    stage: Stage::Commit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "Result or Option that is dropped or unwrapped", many: "Results or Options that are dropped or unwrapped" },
    why: "a dropped error is never seen, and an unwrap turns an ordinary failure into a crash with no words of its own",
    instead: "return it with ?, match on it, or use expect with the reason it cannot fail",
    checks: &[
        Check::Linter(Linted::by(Linter::Clippy, &["clippy::unwrap_used"]).except_in(&[FileKind::Test]).at_the_commit()),
        Check::Linter(Linted::by(Linter::Clippy, &["clippy::let_underscore_must_use", "clippy::let_underscore_future", "unused_must_use"]).at_the_commit()),
    ],
    rewrites: &[Rewrite {
        languages: &[Rust],
        refused: "pub fn title_in(path: &std::path::Path) -> String {\n    std::fs::read_to_string(path).unwrap()\n}",
        write: "pub fn title_in(path: &std::path::Path) -> std::io::Result<String> {\n    std::fs::read_to_string(path)\n}",
    }],
    passing: &[Passing { languages: &[Rust], code: "pub fn size_in(title: Option<&str>) -> usize {\n    title.map_or(0, str::len)\n}" }],
};

pub const CODE_MUST_PARSE: Rule = Rule {
    id: "code-must-parse",
    stage: Stage::Commit,
    counting: Counting::NetGrowth,
    skipped_files: &[],
    counted: Counted { one: "place the language cannot read", many: "places the language cannot read" },
    why: "the file does not load, and no other rule can judge it",
    instead: "fix the syntax the note under each line names",
    checks: &[
        Check::Linter(Linted::by(Linter::Oxlint, &[UNPARSED_CODE]).at_the_commit()),
        Check::Linter(Linted::by(Linter::Ruff, &[UNPARSED_CODE]).at_the_commit()),
        Check::Linter(Linted::by(Linter::ShellCheck, &[UNPARSED_CODE]).at_the_commit()),
    ],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx], refused: "const title = 'deck';\nconst title = 'card';\nexport { title };", write: "export const title = 'card';" },
        Rewrite { languages: &[Python], refused: "def show(title: str, title: str) -> None:\n    print(title)", write: "def show(title: str) -> None:\n    print(title)" },
        Rewrite { languages: &[Shell], refused: "#!/usr/bin/env bash\nif [[ -n \"$1\" ]]; then\n  echo \"$1\"", write: "#!/usr/bin/env bash\nif [[ -n \"$1\" ]]; then\n  echo \"$1\"\nfi" },
    ],
    passing: &[],
};
