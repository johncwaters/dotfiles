use crate::call_target::python::unquote_python;
use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};

pub const LOOSE_TYPES: Rule = Rule {
    id: "no-loose-types",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "any type, Function type or double cast through unknown", many: "any types, Function types or double casts through unknown" },
    why: "it switches the type checker off for every value it touches",
    instead: "write the real type, a generic parameter, or a Protocol; for a value from outside, take unknown (object in Python, Object? in Dart) and narrow it with a check or a schema",
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: loose_script_types_in },
        Check::Tree { languages: &[Python], offsets: loose_python_types_in },
        Check::Text { languages: &[Dart], offsets: loose_dart_types_in },
        Check::Linter(Linted::second_reading_by(Linter::Oxlint, &["typescript(no-explicit-any)"])),
        Check::Linter(Linted::second_reading_by(Linter::Ruff, &["ANN401"])),
        Check::Linter(Linted::by(Linter::Oxlint, &["typescript(no-unsafe-function-type)"])),
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "const invoice: any = await reply.json();",
            write: "const invoice: unknown = await reply.json();\nif (!isInvoice(invoice)) throw new TypeError('not an invoice');",
        },
        Rewrite { languages: &[TypeScript, Tsx], refused: "const invoice = (raw as unknown) as Invoice;", write: "if (!isInvoice(raw)) throw new TypeError('not an invoice');\nconst invoice = raw;" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "type Listener = { onSend: Function };", write: "type Listener = { onSend: (invoice: Invoice) => void };" },
        Rewrite { languages: &[Python], refused: "def send(invoice: Any) -> None:\n    post(invoice)", write: "def send(invoice: Invoice) -> None:\n    post(invoice)" },
        Rewrite { languages: &[Python], refused: "from typing import Any as Payload", write: "from invoices import Invoice as Payload" },
        Rewrite {
            languages: &[Python],
            refused: "import typing as types\n\ndef send(invoice: types.Any) -> None:\n    post(invoice)",
            write: "import typing as types\n\ndef send(invoice: types.Hashable) -> None:\n    post(invoice)",
        },
        Rewrite { languages: &[Dart], refused: "void send(dynamic invoice) {}", write: "void send(Invoice invoice) {}" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "import { any, string } from 'valibot';\nif (rows.some(any)) stop('as any');" },
        Passing { languages: &[Python], code: "from typing import Any\nhas_unpaid = any(row.is_due for row in rows)" },
        Passing { languages: &[Dart], code: "Map<String, dynamic> toJson() => {};" },
    ],
};

const COMMENT_KINDS: [&str; 2] = ["comment", "html_comment"];
const TYPING_MODULES: [&str; 2] = ["typing", "typing_extensions"];
const MAX_TYPING_NAMES: usize = 8;
const MAX_DART_LOOKBACK_SPACES: usize = 8;
const DART_DECLARATION_WORDS: [&str; 7] = ["final", "late", "static", "required", "covariant", "external", "abstract"];

static LOOSE_JSDOC: Pattern = Pattern::new(r#"@(?:type|param|returns?|typedef|property|prop|template|this|satisfies)\s*\{[^{}\n]*(?<!['"\w])any(?!['"\w])[^\n]*"#);
static DART_NAME: Pattern = Pattern::new(r"(?<![\w$])dynamic\??[ \t]+(?!Function\b)[a-z_$][\w$]*(?=\s*[=;,)(}])");
static STRINGIFIED_ANY: Pattern = Pattern::new(r"(?<![\w.])Any(?![\w])|(?<![\w])(?:typing|typing_extensions|t)\.Any(?![\w])");

fn unwrap_parens(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    loop {
        if matches!(current.kind(), "parenthesized_expression" | "parenthesized_type") {
            let Some(inner) = current.children().find(|child| child.is_named() && !COMMENT_KINDS.contains(&child.kind())) else {
                break;
            };
            current = inner;
            continue;
        }
        if current.kind() == "satisfies_expression" {
            let Some(inner) = current.first_child() else {
                break;
            };
            current = inner;
            continue;
        }
        break;
    }
    current
}

fn is_cast_to_unknown(place: Place) -> bool {
    let unwrapped = unwrap_parens(place);
    if unwrapped.kind() == "as_expression" {
        return unwrapped.children().last().is_some_and(|cast_type| unwrap_parens(cast_type).text() == "unknown");
    }
    if unwrapped.kind() == "type_assertion" {
        let Some(first) = unwrapped.children().find(|child| child.is_named()) else {
            return false;
        };
        let cast_type = if first.kind() == "type_arguments" { first.children().find(|child| child.is_named() && !COMMENT_KINDS.contains(&child.kind())) } else { Some(first) };
        return cast_type.is_some_and(|inner| unwrap_parens(inner).text() == "unknown");
    }
    false
}

fn loose_script_types_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let mut offsets = Vec::new();
    for place in tree.places() {
        let is_any = place.kind() == "predefined_type" && place.text() == "any";
        let is_double_cast =
            (place.kind() == "as_expression" && place.first_child().is_some_and(is_cast_to_unknown)) || (place.kind() == "type_assertion" && place.children().last().is_some_and(is_cast_to_unknown));
        if is_any || is_double_cast {
            offsets.push(place.start());
        }
        if COMMENT_KINDS.contains(&place.kind()) {
            offsets.extend(LOOSE_JSDOC.ranges_in(place.text()).into_iter().map(|found| place.start() + found.start));
        }
    }
    offsets
}

fn is_in_an_import(place: Place) -> bool {
    std::iter::successors(place.parent(), |parent| parent.parent()).take(3).any(|parent| parent.kind() == "import_from_statement")
}

fn new_name_of(imported: Place<'_>) -> Option<&str> {
    imported.parent().filter(|parent| parent.kind() == "aliased_import")?.field("alias").map(Place::text)
}

fn is_renamed_typing(place: Place) -> bool {
    place.kind() == "dotted_name" && TYPING_MODULES.contains(&place.text()) && place.parent().is_some_and(|parent| parent.kind() == "aliased_import")
}

fn is_loose_python_type(name: Place, typing_names: &[&str]) -> bool {
    if is_in_an_import(name) {
        return name.parent().and_then(new_name_of).is_some_and(|new_name| new_name != "Any");
    }
    let before = name.text_before();
    let typed_before = typing_names.iter().find_map(|module| before.strip_suffix('.')?.strip_suffix(module)).unwrap_or(before);
    let code_before = typed_before.trim_end_matches([' ', '\t']);
    code_before.ends_with([':', '[', '|', ',', '(']) || code_before.ends_with("->")
}

fn is_inside_literal_subscript(place: Place) -> bool {
    std::iter::successors(place.parent(), |parent| parent.parent()).take(5).any(|parent| parent.kind() == "subscript" && parent.field("value").is_some_and(|base| base.text().ends_with("Literal")))
}

fn is_in_python_type_context(place: Place) -> bool {
    if is_inside_literal_subscript(place) {
        return false;
    }
    let is_in_type = std::iter::successors(place.parent(), |parent| parent.parent()).take(6).any(|parent| parent.kind() == "type");
    if is_in_type {
        return true;
    }
    place
        .parent()
        .filter(|parent| parent.kind() == "argument_list" && parent.children().find(|child| child.is_named()) == Some(place))
        .and_then(Place::parent)
        .filter(|call| call.kind() == "call")
        .and_then(|call| call.field("function"))
        .is_some_and(|callee| callee.text() == "cast" || callee.text().ends_with(".cast"))
}

fn is_stringified_any(place: Place, typing_names: &[&str]) -> bool {
    if place.kind() != "string" || !is_in_python_type_context(place) {
        return false;
    }
    let Some(content) = unquote_python(place.text()) else {
        return false;
    };
    if STRINGIFIED_ANY.matches(&content) {
        return true;
    }
    typing_names.iter().any(|module| content.contains(&format!("{module}.Any")))
}

fn loose_python_types_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let new_names = tree.places().filter(|place| is_renamed_typing(*place)).filter_map(new_name_of);
    let typing_names: Vec<&str> = TYPING_MODULES.into_iter().chain(["t"]).chain(new_names.take(MAX_TYPING_NAMES)).collect();
    let loose_names = tree.places().filter(|place| (place.kind() == "identifier" && place.text() == "Any" && is_loose_python_type(*place, &typing_names)) || is_stringified_any(*place, &typing_names));
    loose_names.map(Place::start).collect()
}

fn declares_a_dart_name(code: &str, start: usize) -> bool {
    let before = code[..start].trim_end_matches([' ', '\t']);
    let space_count = start - before.len();
    let earlier_word = before.rsplit(|letter: char| !letter.is_ascii_alphabetic()).next().unwrap_or_default();
    let follows_a_keyword = space_count > 0 && DART_DECLARATION_WORDS.contains(&earlier_word);
    let follows_a_type = space_count <= MAX_DART_LOOKBACK_SPACES && before.ends_with(|letter: char| letter.is_ascii_alphanumeric() || "_$.<".contains(letter));
    follows_a_keyword || !follows_a_type
}

fn loose_dart_types_in(masked: &MaskedText) -> Vec<usize> {
    let named = DART_NAME.ranges_in(&masked.code).into_iter().map(|found| found.start);
    named.filter(|start| declares_a_dart_name(&masked.code, *start)).collect()
}
