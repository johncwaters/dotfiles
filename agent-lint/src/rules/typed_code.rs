use crate::file_kind::FileKind;
use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const PROMISE_CODES: &[&str] = &["typescript(no-floating-promises)", "typescript(no-misused-promises)"];
const OBJECT_TEXT_CODES: &[&str] = &["typescript(no-base-to-string)"];
const LEAKS: &[&str] = &["typescript(no-unsafe-argument)", "typescript(no-unsafe-assignment)", "typescript(no-unsafe-call)", "typescript(no-unsafe-member-access)", "typescript(no-unsafe-return)"];
const MISTAKES_ONLY_TYPES_SHOW: &[&str] = &[
    "typescript(TS",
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
    checks: &[Check::Tree { languages: &[TypeScript, Tsx], offsets: unawaited_promise_collections_in }, Check::Linter(Linted::by(Linter::Oxlint, PROMISE_CODES).after_the_edit())],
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
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "export function labelOf(count: number): string {\n  return `${count} cards`;\n}" },
        Passing { languages: &[TypeScript, Tsx], code: "class Card {\n  toString(): string {\n    return 'card';\n  }\n}\nexport function labelOf(card: Card): string {\n  return `${card}`;\n}" },
    ],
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
    code.starts_with("typescript(TS") || [PROMISE_CODES, LEAKS, OBJECT_TEXT_CODES, MISTAKES_ONLY_TYPES_SHOW].iter().any(|group| group.contains(&code))
}

const PASSIVE_COLLECTION_METHODS: [&str; 8] = ["push", "unshift", "add", "set", "length", "size", "includes", "indexOf"];
const FUNCTION_KINDS: [&str; 4] = ["function_declaration", "function_expression", "arrow_function", "method_definition"];
const MAX_CALLBACK_PLACES: usize = 256;

fn is_async_declaration(place: Place) -> bool {
    place.children().any(|child| child.kind() == "async") || place.field("return_type").is_some_and(|kind| kind.text().contains("Promise<"))
}

fn async_function_names<'tree>(tree: &'tree SyntaxTree<'tree>) -> HashSet<&'tree str> {
    let mut names = HashSet::new();
    for place in tree.places() {
        if matches!(place.kind(), "function_declaration" | "method_definition") && is_async_declaration(place) {
            names.extend(place.field("name").map(Place::text));
        }
        if place.kind() == "variable_declarator"
            && let (Some(name), Some(value)) = (place.field("name").filter(|node| node.kind() == "identifier"), place.field("value"))
            && matches!(value.kind(), "arrow_function" | "function_expression")
            && is_async_declaration(value)
        {
            names.insert(name.text());
        }
    }
    names
}

fn produces_promise(expression: Place, async_names: &HashSet<&str>) -> bool {
    match expression.kind() {
        "new_expression" => expression.field("constructor").is_some_and(|ctor| ctor.text() == "Promise"),
        "call_expression" => {
            let Some(callee) = expression.field("function") else {
                return false;
            };
            let callee_text = callee.text();
            if matches!(callee_text, "fetch" | "Promise.resolve" | "Promise.reject") || async_names.contains(callee_text) {
                return true;
            }
            callee.kind() == "member_expression" && callee.field("property").is_some_and(|prop| async_names.contains(prop.text()))
        }
        _ => false,
    }
}

fn body_returns_promise(callback: Place, async_names: &HashSet<&str>) -> bool {
    let Some(body) = callback.field("body") else {
        return false;
    };
    if body.kind() != "statement_block" {
        return produces_promise(body, async_names);
    }
    let mut skipped_until = 0;
    for node in body.within().take(MAX_CALLBACK_PLACES) {
        if node.start() < skipped_until {
            continue;
        }
        if FUNCTION_KINDS.contains(&node.kind()) {
            skipped_until = node.range().end;
            continue;
        }
        if node.kind() == "return_statement" && node.children().find(|child| child.is_named()).is_some_and(|returned| produces_promise(returned, async_names)) {
            return true;
        }
    }
    false
}

fn is_promise_callback(callback: Place, async_names: &HashSet<&str>) -> bool {
    if matches!(callback.kind(), "arrow_function" | "function_expression") {
        return is_async_declaration(callback) || body_returns_promise(callback, async_names);
    }
    if callback.kind() == "identifier" {
        return async_names.contains(callback.text());
    }
    callback.kind() == "member_expression" && callback.field("property").is_some_and(|prop| async_names.contains(prop.text()))
}

fn unwrap_set_argument(value: Place<'_>) -> Place<'_> {
    if value.kind() == "new_expression"
        && value.field("constructor").is_some_and(|ctor| ctor.text() == "Set")
        && let Some(inner) = value.field("arguments").and_then(|args| args.children().find(|child| child.is_named()))
    {
        return inner;
    }
    value
}

fn collects_promises_value(raw_value: Place, async_names: &HashSet<&str>) -> bool {
    let value = unwrap_set_argument(raw_value);
    if value.kind() == "array" {
        return value.children().filter(|child| child.is_named()).any(|element| produces_promise(element, async_names));
    }
    if value.kind() != "call_expression" {
        return false;
    }
    let Some(callee) = value.field("function").filter(|node| node.kind() == "member_expression") else {
        return false;
    };
    let property = callee.field("property").map(Place::text).unwrap_or_default();
    let args: Vec<Place> = value.field("arguments").map(|list| list.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
    if matches!(property, "map" | "flatMap") && args.first().is_some_and(|callback| is_promise_callback(*callback, async_names)) {
        return true;
    }
    callee.field("object").is_some_and(|owner| owner.text() == "Array") && property == "from" && args.get(1).is_some_and(|callback| is_promise_callback(*callback, async_names))
}

fn is_console_argument(identifier: Place) -> bool {
    let Some(arguments) = identifier.parent().filter(|parent| parent.kind() == "arguments") else {
        return false;
    };
    arguments
        .parent()
        .filter(|parent| parent.kind() == "call_expression")
        .and_then(|call| call.field("function"))
        .filter(|callee| callee.kind() == "member_expression")
        .and_then(|callee| callee.field("object"))
        .is_some_and(|owner| owner.text() == "console")
}

fn is_passive_collection_read(identifier: Place) -> bool {
    let Some(parent) = identifier.parent() else {
        return false;
    };
    if parent.kind() == "variable_declarator" && identifier.is_field("name") {
        return true;
    }
    if parent.kind() == "assignment_expression" && identifier.is_field("left") {
        return true;
    }
    if parent.kind() == "expression_statement" || (parent.kind() == "unary_expression" && parent.operator() == Some("void")) {
        return true;
    }
    if is_console_argument(identifier) {
        return true;
    }
    parent.kind() == "member_expression" && identifier.is_field("object") && parent.field("property").is_some_and(|prop| PASSIVE_COLLECTION_METHODS.contains(&prop.text()))
}

fn is_exported_declarator(declarator: Place) -> bool {
    declarator.parent().and_then(Place::parent).is_some_and(|parent| parent.kind() == "export_statement")
}

struct PromiseCollection {
    offset: usize,
    has_promises: bool,
    is_consumed: bool,
}

struct PromiseScope<'tree> {
    end: usize,
    names: Vec<&'tree str>,
}

#[derive(Default)]
struct PromiseTracker<'tree> {
    scopes: Vec<PromiseScope<'tree>>,
    bindings: HashMap<&'tree str, Vec<PromiseCollection>>,
    offsets: Vec<usize>,
}

impl<'tree> PromiseTracker<'tree> {
    fn close_ended(&mut self, offset: usize) {
        while let Some(ended) = self.scopes.pop_if(|scope| scope.end <= offset) {
            self.flush_scope(ended);
        }
    }

    fn flush_scope(&mut self, ended: PromiseScope<'tree>) {
        for name in ended.names {
            if let Some(entry) = self.bindings.get_mut(name).and_then(Vec::pop)
                && entry.has_promises
                && !entry.is_consumed
            {
                self.offsets.push(entry.offset);
            }
        }
    }

    fn declare(&mut self, name: &'tree str, offset: usize, has_promises: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.names.push(name);
            self.bindings.entry(name).or_default().push(PromiseCollection { offset, has_promises, is_consumed: false });
        }
    }

    fn mark_has_promises(&mut self, name: &str) {
        if let Some(entry) = self.bindings.get_mut(name).and_then(|stack| stack.last_mut()) {
            entry.has_promises = true;
        }
    }

    fn mark_consumed(&mut self, name: &str) {
        if let Some(entry) = self.bindings.get_mut(name).and_then(|stack| stack.last_mut()) {
            entry.is_consumed = true;
        }
    }

    fn finish(mut self) -> Vec<usize> {
        while let Some(ended) = self.scopes.pop() {
            self.flush_scope(ended);
        }
        self.offsets.sort_unstable();
        self.offsets.dedup();
        self.offsets
    }
}

fn record_declarator<'tree>(node: Place<'tree>, async_names: &HashSet<&str>, tracker: &mut PromiseTracker<'tree>) {
    if is_exported_declarator(node) {
        return;
    }
    let Some(name) = node.field("name").filter(|place| place.kind() == "identifier") else {
        return;
    };
    let has_promises = node.field("value").is_some_and(|value| collects_promises_value(value, async_names));
    let is_empty_collection = node.field("value").is_some_and(|value| value.text().trim() == "[]" || value.text().starts_with("new Set"));
    if has_promises || is_empty_collection {
        tracker.declare(name.text(), node.start(), has_promises);
    }
}

fn record_push_call(node: Place<'_>, async_names: &HashSet<&str>, tracker: &mut PromiseTracker<'_>) {
    let Some(callee) = node.field("function").filter(|place| place.kind() == "member_expression") else {
        return;
    };
    if !callee.field("property").is_some_and(|prop| matches!(prop.text(), "push" | "unshift" | "add")) {
        return;
    }
    let Some(receiver) = callee.field("object").filter(|place| place.kind() == "identifier") else {
        return;
    };
    if node.field("arguments").is_some_and(|args| args.children().filter(|child| child.is_named()).any(|arg| produces_promise(arg, async_names))) {
        tracker.mark_has_promises(receiver.text());
    }
}

fn unawaited_promise_collections_in(tree: &SyntaxTree) -> Vec<usize> {
    let async_names = async_function_names(tree);
    let mut tracker = PromiseTracker::default();
    for place in tree.places() {
        tracker.close_ended(place.start());
        match place.kind() {
            "program" | "statement_block" => tracker.scopes.push(PromiseScope { end: place.range().end, names: Vec::new() }),
            "variable_declarator" => record_declarator(place, &async_names, &mut tracker),
            "assignment_expression" => {
                if let (Some(left), Some(right)) = (place.field("left").filter(|node| node.kind() == "identifier"), place.field("right"))
                    && collects_promises_value(right, &async_names)
                {
                    tracker.mark_has_promises(left.text());
                }
            }
            "call_expression" => record_push_call(place, &async_names, &mut tracker),
            "identifier" if !is_passive_collection_read(place) => tracker.mark_consumed(place.text()),
            _ => {}
        }
    }
    tracker.finish()
}
