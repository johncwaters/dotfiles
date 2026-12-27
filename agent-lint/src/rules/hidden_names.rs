use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

pub const HIDDEN_NAMES: Rule = Rule {
    id: "no-hidden-names",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "name that hides an outer one", many: "names that hide an outer one" },
    why: "two values share one name, so a line reads as if it used the outer value and gets the inner one",
    instead: "name the inner value for what it is there; where it hides a Python builtin such as list or type, use the domain word",
    checks: &[
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-shadow)"])),
        Check::Linter(Linted::by(Linter::PythonScopes, &["house(no-shadow)"]).except_in(&[FileKind::Test])),
        Check::Linter(Linted::by(Linter::Ruff, &["A001", "A002", "A004", "A006"])),
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "const card = deck.top();\nfor (const card of deck.cards) show(card);",
            write: "const topCard = deck.top();\nfor (const card of deck.cards) show(card);",
        },
        Rewrite {
            languages: &[Python],
            refused: "def show_all(cards: list[Card]) -> None:\n    def show(cards: list[Card]) -> None:\n        print(cards)\n\n    show(cards)",
            write: "def show_all(cards: list[Card]) -> None:\n    def show(shown: list[Card]) -> None:\n        print(shown)\n\n    show(cards)",
        },
        Rewrite { languages: &[Python], refused: "def find(type: str) -> Card:\n    return cards[type]", write: "def find(card_type: str) -> Card:\n    return cards[card_type]" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "function first(deck) {\n  const card = deck[0];\n  return card;\n}\nfunction last(deck) {\n  const card = deck.at(-1);\n  return card;\n}" },
        Passing {
            languages: &[TypeScript],
            code: "import { actions, kea, key, listeners, props } from 'kea';\nexport const deckLogic = kea([\n  key((props) => props.id),\n  listeners(({ actions }) => ({ load: () => actions.load() })),\n]);",
        },
        Passing { languages: &[Python], code: "def find(id: str) -> Card:\n    return cards[id]" },
    ],
};
