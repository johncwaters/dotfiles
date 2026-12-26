use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Python, Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};

pub const LOOSE_TYPES: Rule = Rule {
    id: "no-loose-types",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "any type or double cast through unknown", many: "any types or double casts through unknown" },
    why: "it switches the type checker off for every value it touches",
    instead: "write the real type, a generic parameter, or a Protocol; for a value from outside, take unknown (object in Python, Object? in Dart) and narrow it with a check or a schema",
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: loose_script_types_in },
        Check::Nodes { languages: &[Python], node_kinds: &["identifier"], counts: is_loose_python_type },
        Check::Text { languages: &[Dart], offsets: loose_dart_types_in },
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "const invoice: any = await reply.json();",
            write: "const invoice: unknown = await reply.json();\nif (!isInvoice(invoice)) throw new TypeError('not an invoice');",
        },
        Rewrite { languages: &[Python], refused: "def send(invoice: Any) -> None:\n    post(invoice)", write: "def send(invoice: Invoice) -> None:\n    post(invoice)" },
        Rewrite { languages: &[Dart], refused: "void send(dynamic invoice) {}", write: "void send(Invoice invoice) {}" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "import { any, string } from 'valibot';\nif (rows.some(any)) stop('as any');" },
        Passing { languages: &[Python], code: "from typing import Any\nhas_unpaid = any(row.is_due for row in rows)" },
        Passing { languages: &[Dart], code: "Map<String, dynamic> toJson() => {};" },
    ],
};

const COMMENT_KINDS: [&str; 2] = ["comment", "html_comment"];
const MAX_DART_LOOKBACK_SPACES: usize = 8;
const DART_DECLARATION_WORDS: [&str; 7] = ["final", "late", "static", "required", "covariant", "external", "abstract"];

static LOOSE_JSDOC: Pattern = Pattern::new(r#"@(?:type|param|returns?|typedef|property|prop|template|this|satisfies)\s*\{[^{}\n]*(?<!['"\w])any(?!['"\w])[^\n]*"#);
static DART_NAME: Pattern = Pattern::new(r"(?<![\w$])dynamic\??[ \t]+(?!Function\b)[a-z_$][\w$]*(?=\s*[=;,)(}])");

fn is_cast_to_unknown(place: Place) -> bool {
    place.kind() == "as_expression" && place.children().last().is_some_and(|cast_type| cast_type.text() == "unknown")
}

fn loose_script_types_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let mut offsets = Vec::new();
    for place in tree.places() {
        let is_any = place.kind() == "predefined_type" && place.text() == "any";
        let is_double_cast = place.kind() == "as_expression" && place.first_child().is_some_and(is_cast_to_unknown);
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

fn is_loose_python_type(place: Place) -> bool {
    if place.text() != "Any" || is_in_an_import(place) {
        return false;
    }
    let before = place.text_before().strip_suffix("typing.").or(place.text_before().strip_suffix("t.")).unwrap_or(place.text_before());
    let code_before = before.trim_end_matches([' ', '\t']);
    code_before.ends_with([':', '[', '|', ',', '(']) || code_before.ends_with("->")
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
