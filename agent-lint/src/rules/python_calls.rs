use crate::file_kind::FileKind;
use crate::language::Language::Python;
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const BLIND_EXCEPTS: Rule = Rule {
    id: "no-blind-except",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "except that catches everything or drops the error", many: "excepts that catch everything or drop the error" },
    why: "it also catches the typo and the missing file nobody thought of, and the program goes on as if nothing happened",
    instead: "name the exception this line can raise and handle it, report it, or raise it again; use contextlib.suppress for the one that is expected",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["BLE001", "E722"])), Check::Linter(Linted::second_reading_by(Linter::Ruff, &["S110"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "try:\n    cards = read_cards(path)\nexcept Exception:\n    cards = []",
        write: "try:\n    cards = read_cards(path)\nexcept FileNotFoundError:\n    cards = []",
    }],
    passing: &[Passing { languages: &[Python], code: "try:\n    send(card)\nexcept Exception:\n    close(port)\n    raise" }],
};

pub const UNCHECKED_SUBPROCESSES: Rule = Rule {
    id: "subprocess-check",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "subprocess.run with no check=", many: "subprocess.run calls with no check=" },
    why: "a command that fails looks like one that worked, and the next line reads output that is not there",
    instead: "pass check=True, or check=False where the code reads returncode itself",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["PLW1510"]))],
    rewrites: &[Rewrite { languages: &[Python], refused: "import subprocess\n\nsubprocess.run([\"git\", \"fetch\"])", write: "import subprocess\n\nsubprocess.run([\"git\", \"fetch\"], check=True)" }],
    passing: &[Passing { languages: &[Python], code: "import subprocess\n\nis_clean = subprocess.run([\"git\", \"diff\", \"--quiet\"], check=False).returncode == 0" }],
};

pub const LOST_ASYNC_WORK: Rule = Rule {
    id: "no-lost-async-work",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "lost task or blocked event loop", many: "lost tasks or blocked event loops" },
    why: "a task nobody holds can be collected before it ends and its error is never seen, and one blocking call stops every other task",
    instead: "keep the task and await it, or start it in a TaskGroup; call the async form of whatever blocks",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["RUF006", "ASYNC"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    for card in cards:\n        asyncio.create_task(send(card))",
        write: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    async with asyncio.TaskGroup() as group:\n        for card in cards:\n            group.create_task(send(card))",
    }],
    passing: &[Passing { languages: &[Python], code: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    await asyncio.gather(*(send(card) for card in cards))" }],
};

pub const MISSING_ANNOTATIONS: Rule = Rule {
    id: "python-annotations",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test],
    counted: Counted { one: "missing Python type", many: "missing Python types" },
    why: "the type checker skips what has no type, so a wrong call is found when it runs",
    instead: "write the type of every parameter and of the return value, -> None included",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["ANN"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "def price_of(card, count=1):\n    return card.price * count",
        write: "def price_of(card: Card, count: int = 1) -> int:\n    return card.price * count",
    }],
    passing: &[Passing { languages: &[Python], code: "class Deck:\n    def close(self) -> None:\n        self.port.close()" }],
};
