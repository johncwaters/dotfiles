use crate::file_kind::FileKind;
use crate::language::Language::{Python, Shell, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

const EVERY_CODE_NO_OTHER_RULE_NAMES: &[&str] = &[""];

static TERMINAL_ESCAPE: Pattern = Pattern::new(r"(?i)(?:\\x1b|\\u001b|\\u\{0*1b\}|\\033|\\x9b|\\u009b|\\u\{0*9b\}|\x1b)");

fn is_not_a_terminal_escape(line: &str) -> bool {
    !TERMINAL_ESCAPE.matches(line)
}

pub const KNOWN_MISTAKES: Rule = Rule {
    id: "no-known-mistakes",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "known mistake", many: "known mistakes" },
    why: "it is a trap the linter proves from this file alone, so leaving it only moves the work to the review",
    instead: "fix what the note under each line names",
    checks: &[
        Check::Linter(Linted::by(Linter::Oxlint, EVERY_CODE_NO_OTHER_RULE_NAMES)),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-control-regex)"]).on_lines(is_not_a_terminal_escape)),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-self-assign)"]).except_in(&[FileKind::Svelte])),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-unused-expressions)"]).except_in(&[FileKind::Svelte, FileKind::Test])),
        Check::Linter(Linted::by(Linter::Ruff, EVERY_CODE_NO_OTHER_RULE_NAMES)),
        Check::Linter(Linted::by(Linter::ShellCheck, EVERY_CODE_NO_OTHER_RULE_NAMES)),
    ],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx], refused: "if (typeof title === \"strnig\") show(title);", write: "if (typeof title === \"string\") show(title);" },
        Rewrite {
            languages: &[Python],
            refused: "def add(card: Card, deck: list[Card] = []) -> None:\n    deck.append(card)",
            write: "def add(card: Card, deck: list[Card]) -> None:\n    deck.append(card)",
        },
        Rewrite { languages: &[Shell], refused: "#!/usr/bin/env bash\nfolder=\"$1\"\ncp $folder/card.txt .", write: "#!/usr/bin/env bash\nfolder=\"$1\"\ncp \"$folder/card.txt\" ." },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "import { show } from './deck';\nconst unused = 1;" },
        Passing { languages: &[TypeScript, Tsx], code: "export const plain = (text: string): string => text.replace(/\\x1b\\[[0-9;]*m/g, '');" },
        Passing { languages: &[Python], code: "import json\n\nshow(cards)" },
        Passing { languages: &[Shell], code: "#!/usr/bin/env bash\nsource ./deck.sh\nunused=1" },
    ],
};
