use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

const PROMISE_CODES: &[&str] = &["typescript(no-floating-promises)", "typescript(no-misused-promises)"];
const OBJECT_TEXT_CODES: &[&str] = &["typescript(no-base-to-string)", "typescript(restrict-template-expressions)"];
const LEAKS: &[&str] = &["typescript(no-unsafe-argument)", "typescript(no-unsafe-assignment)", "typescript(no-unsafe-call)", "typescript(no-unsafe-member-access)", "typescript(no-unsafe-return)"];
const MISTAKES_ONLY_TYPES_SHOW: &[&str] = &[
    "typescript(await-thenable)",
    "typescript(no-array-delete)",
    "typescript(no-duplicate-type-constituents)",
    "typescript(no-for-in-array)",
    "typescript(no-implied-eval)",
    "typescript(no-meaningless-void-operator)",
    "typescript(no-misused-spread)",
    "typescript(no-redundant-type-constituents)",
    "typescript(no-unsafe-unary-minus)",
    "typescript(no-useless-default-assignment)",
    "typescript(require-array-sort-compare)",
    "typescript(unbound-method)",
];

pub const LOST_PROMISES: Rule = Rule {
    id: "no-lost-promises",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "promise nobody waits for", many: "promises nobody waits for" },
    why: "its error reaches nobody and the next line runs before the work is done; a bare void only hides that",
    instead: "await it, return it, or give it a .catch that handles the error",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, PROMISE_CODES).after_the_edit())],
    rewrites: &[Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "async function save(title: string): Promise<string> {\n  return Promise.resolve(title);\n}\n\nexport function close(): void {\n  void save('last');\n}",
        write: "async function save(title: string): Promise<string> {\n  return Promise.resolve(title);\n}\n\nexport async function close(): Promise<void> {\n  await save('last');\n}",
    }],
    passing: &[Passing {
        languages: &[TypeScript, Tsx],
        code: "async function save(title: string): Promise<string> {\n  return Promise.resolve(title);\n}\n\nexport function close(): Promise<string> {\n  return save('last');\n}",
    }],
};

pub const LEAKED_ANY: Rule = Rule {
    id: "no-leaked-any",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "value of type any put to use", many: "values of type any put to use" },
    why: "the compiler checks nothing that touches an any, so a wrong field or a missing value is found when it runs",
    instead: "take the value as unknown where it comes in, and narrow or parse it before use",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, LEAKS).after_the_edit())],
    rewrites: &[Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "export function titleIn(text: string): string {\n  const card = JSON.parse(text);\n  return card.title;\n}",
        write: "export function titleIn(text: string): string {\n  const card: unknown = JSON.parse(text);\n  const hasTitle = typeof card === 'object' && card !== null && 'title' in card;\n  return hasTitle ? String(card.title) : '';\n}",
    }],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "export function sizeOf(titles: string[]): number {\n  return titles.length;\n}" }],
};

pub const OBJECT_TEXT: Rule = Rule {
    id: "no-object-text",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "object turned into text", many: "objects turned into text" },
    why: "an object with no text form of its own prints as [object Object], so the message or key says nothing",
    instead: "narrow the value first, then write the field you mean, or use JSON.stringify",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, OBJECT_TEXT_CODES).after_the_edit())],
    rewrites: &[Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "export function labelOf(card: { title: string }): string {\n  return String(card);\n}",
        write: "export function labelOf(card: { title: string }): string {\n  return card.title;\n}",
    }],
    passing: &[Passing { languages: &[TypeScript, Tsx], code: "export function labelOf(count: number): string {\n  return `${count} cards`;\n}" }],
};

pub const TYPE_ERRORS: Rule = Rule {
    id: "no-type-errors",
    stage: Stage::AfterEdit,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "mistake the types show", many: "mistakes the types show" },
    why: "the types prove that this line does not do what it says, whatever a test of another line reports",
    instead: "fix what the note under each line names; where the declared type is the wrong part, correct the type and never silence the checker",
    checks: &[Check::Linter(Linted::by(Linter::Oxlint, MISTAKES_ONLY_TYPES_SHOW).after_the_edit()), Check::Linter(Linted::by(Linter::Ty, &[""]).after_the_edit())],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "export function sorted(sizes: number[]): number[] {\n  return sizes.sort();\n}",
            write: "export function sorted(sizes: number[]): number[] {\n  return sizes.sort((left, right) => left - right);\n}",
        },
        Rewrite { languages: &[Python], refused: "def size_of(title: str) -> int:\n    return title.upper()", write: "def size_of(title: str) -> int:\n    return len(title)" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "export function largest(sizes: number[]): number {\n  return Math.max(...sizes);\n}" },
        Passing { languages: &[Python], code: "def first_of(titles: list[str]) -> str | None:\n    return titles[0] if titles else None" },
    ],
};

pub fn is_type_aware_code(code: &str) -> bool {
    [PROMISE_CODES, LEAKS, OBJECT_TEXT_CODES, MISTAKES_ONLY_TYPES_SHOW].iter().any(|group| group.contains(&code))
}
