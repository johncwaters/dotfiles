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
static QUALIFIED_STRINGIFIED_ANY: Pattern = Pattern::new(r"(?<![\w])(?:typing|typing_extensions|t)\.Any(?![\w])");

fn unwrap_parens(place: Place<'_>) -> Place<'_> {
    let limit = place.max_depth();
    let mut current = place;
    for _ in 0..limit {
        current = current.unwrap_kinds_bounded(&["parenthesized_expression", "parenthesized_type"], &COMMENT_KINDS, limit);
        if current.kind() != "satisfies_expression" {
            break;
        }
        let Some(inner) = current.first_child() else {
            break;
        };
        current = inner;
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

fn enclosing_import_from(place: Place<'_>) -> Option<Place<'_>> {
    std::iter::successors(place.parent(), |parent| parent.parent()).take(3).find(|parent| parent.kind() == "import_from_statement")
}

fn new_name_of(imported: Place<'_>) -> Option<&str> {
    imported.parent().filter(|parent| parent.kind() == "aliased_import")?.field("alias").map(Place::text)
}

fn is_renamed_typing(place: Place) -> bool {
    place.kind() == "dotted_name" && TYPING_MODULES.contains(&place.text()) && place.parent().is_some_and(|parent| parent.kind() == "aliased_import")
}

fn generic_target_and_first_arg(node: Place<'_>) -> Option<(&str, Option<Place<'_>>)> {
    if node.kind() == "subscript" {
        let base = node.field("value")?.text();
        let first_arg = node.children().find(|child| child.is_field("subscript"));
        return Some((base, first_arg));
    }
    if node.kind() == "generic_type" {
        let mut named = node.children().filter(|child| child.is_named());
        let base = named.next()?.text();
        let first_arg = named.find(|child| child.kind() == "type_parameter").and_then(|params| params.children().find(|child| child.is_named()));
        return Some((base, first_arg));
    }
    None
}

fn is_inside_literal_subscript(place: Place) -> bool {
    std::iter::successors(place.parent(), |parent| parent.parent()).take(12).filter_map(generic_target_and_first_arg).any(|(base, _)| base == "Literal" || base.ends_with(".Literal"))
}

fn is_inside_annotated_metadata(place: Place) -> bool {
    for parent in std::iter::successors(place.parent(), |parent| parent.parent()).take(16) {
        let Some((base, Some(first_arg))) = generic_target_and_first_arg(parent) else {
            continue;
        };
        if base != "Annotated" && !base.ends_with(".Annotated") {
            continue;
        }
        let is_in_type_arg = first_arg.range().start <= place.start() && place.range().end <= first_arg.range().end;
        if !is_in_type_arg {
            return true;
        }
    }
    false
}

fn is_type_checking_if(place: Place<'_>) -> bool {
    if place.kind() != "if_statement" {
        return false;
    }
    let Some(condition) = place.field("condition") else {
        return false;
    };
    let unwrapped = condition.unwrap_kinds(&["parenthesized_expression"]);
    (unwrapped.kind() == "identifier" && unwrapped.text() == "TYPE_CHECKING") || (unwrapped.kind() == "attribute" && unwrapped.field("attribute").is_some_and(|attr| attr.text() == "TYPE_CHECKING"))
}

fn is_module_level_statement(place: Place<'_>) -> bool {
    let statement = place.parent().filter(|parent| matches!(parent.kind(), "decorated_definition" | "expression_statement")).unwrap_or(place);
    let Some(container) = statement.parent() else {
        return false;
    };
    if container.kind() == "module" {
        return true;
    }
    container.kind() == "block" && container.parent().is_some_and(|outer| is_type_checking_if(outer) && outer.parent().is_some_and(|top| top.kind() == "module"))
}

fn is_bare_any_shadowed(tree: &SyntaxTree, typing_names: &[&str]) -> bool {
    let mut has_other_any = false;
    let mut has_typing_any = false;
    for place in tree.places() {
        if !is_module_level_statement(place) {
            continue;
        }
        if place.kind() == "class_definition" && place.field("name").is_some_and(|name| name.text() == "Any") {
            has_other_any = true;
        }
        if place.kind() == "assignment"
            && place.field("left").is_some_and(|left| left.text() == "Any")
            && place.field("right").is_some_and(|right| typing_names.iter().any(|module| right.text() == format!("{module}.Any")))
        {
            has_typing_any = true;
        }
        if place.kind() != "import_from_statement" {
            continue;
        }
        let module = place.field("module_name").map(Place::text).unwrap_or_default();
        let is_typing = TYPING_MODULES.contains(&module);
        for child in place.children().filter(|child| child.is_named() && !child.is_field("module_name")) {
            let local_name = match child.kind() {
                "dotted_name" => Some(child.text()),
                "aliased_import" => child.field("alias").map(Place::text),
                _ => None,
            };
            if local_name == Some("Any") {
                has_typing_any |= is_typing;
                has_other_any |= !is_typing;
            }
        }
    }
    has_other_any && !has_typing_any
}

fn is_cast_type_argument(node: Place<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let list = if parent.kind() == "keyword_argument" && parent.field("name").is_some_and(|name| name.text() == "typ") && parent.field("value") == Some(node) {
        parent.parent().filter(|outer| outer.kind() == "argument_list")
    } else {
        (parent.kind() == "argument_list" && parent.children().find(|child| child.is_named()) == Some(node)).then_some(parent)
    };
    list.and_then(Place::parent).filter(|call| call.kind() == "call").and_then(|call| call.field("function")).is_some_and(|callee| callee.text() == "cast" || callee.text().ends_with(".cast"))
}

fn is_in_python_type_ast(expr: Place<'_>) -> bool {
    let mut is_in_type = false;
    for ancestor in std::iter::successors(Some(expr), |node| node.parent()).take(16) {
        if matches!(ancestor.kind(), "block" | "function_definition" | "class_definition" | "module") {
            break;
        }
        if ancestor.kind() == "type_alias_statement" {
            return ancestor.field("right").is_some_and(|right| right.range().start <= expr.start() && expr.range().end <= right.range().end);
        }
        if ancestor.kind() == "type" {
            is_in_type = true;
        }
        if is_cast_type_argument(ancestor) {
            return true;
        }
    }
    is_in_type
}

fn is_loose_python_type(name: Place, typing_names: &[&str], is_shadowed: bool) -> bool {
    if let Some(import_stmt) = enclosing_import_from(name) {
        let is_typing = import_stmt.field("module_name").is_some_and(|module| TYPING_MODULES.contains(&module.text()));
        return is_typing && name.parent().and_then(new_name_of).is_some_and(|new_name| new_name != "Any");
    }
    if is_inside_literal_subscript(name) || is_inside_annotated_metadata(name) {
        return false;
    }
    let before = name.text_before();
    let qualified_before = typing_names.iter().find_map(|module| before.strip_suffix('.')?.strip_suffix(module));
    if qualified_before.is_none() && is_shadowed {
        return false;
    }
    let code_before = qualified_before.unwrap_or(before).trim_end_matches([' ', '\t']);
    if code_before.ends_with([':', '[', '|', ',', '(']) || code_before.ends_with("->") {
        return true;
    }
    let expr = if qualified_before.is_some() { name.parent().filter(|parent| parent.kind() == "attribute").unwrap_or(name) } else { name };
    is_in_python_type_ast(expr)
}

fn is_in_python_type_context(place: Place) -> bool {
    if is_inside_literal_subscript(place) || is_inside_annotated_metadata(place) {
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

fn is_stringified_any(place: Place, typing_names: &[&str], is_shadowed: bool) -> bool {
    if place.kind() != "string" || !is_in_python_type_context(place) {
        return false;
    }
    let Some(content) = unquote_python(place.text()) else {
        return false;
    };
    let matches_pattern = if is_shadowed { QUALIFIED_STRINGIFIED_ANY.matches(&content) } else { STRINGIFIED_ANY.matches(&content) };
    matches_pattern || typing_names.iter().any(|module| content.contains(&format!("{module}.Any")))
}

fn loose_python_types_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let new_names = tree.places().filter(|place| is_renamed_typing(*place)).filter_map(new_name_of);
    let typing_names: Vec<&str> = TYPING_MODULES.into_iter().chain(["t"]).chain(new_names.take(MAX_TYPING_NAMES)).collect();
    let is_shadowed = is_bare_any_shadowed(tree, &typing_names);
    let loose_names = tree
        .places()
        .filter(|place| (place.kind() == "identifier" && place.text() == "Any" && is_loose_python_type(*place, &typing_names, is_shadowed)) || is_stringified_any(*place, &typing_names, is_shadowed));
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
