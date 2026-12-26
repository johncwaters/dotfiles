use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::Place;

const TERNARY: &str = "ternary_expression";

static DART_TOKEN: Pattern = Pattern::new(r"[;,{}\[\]()]|(?<!\.)\.\.(?!\.)|\belse\b|\s\?\s");

pub const NESTED_TERNARIES: Rule = Rule {
    id: "no-nested-ternaries",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "ternary inside a ternary", many: "ternaries inside ternaries" },
    why: "the reader has to match each branch to its condition by counting question marks",
    instead: "look the value up in a map, or move the choice into a named function that returns early",
    checks: &[Check::Nodes { languages: &[TypeScript, Tsx], node_kinds: &[TERNARY], counts: is_a_branch_of_a_ternary }, Check::Text { languages: &[Dart], offsets: chained_ternaries_in }],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "const label = isPaid ? \"Paid\" : isLate ? \"Late\" : \"Open\";",
            write: "function labelOf({ isPaid, isLate }) {\n  if (isPaid) return \"Paid\";\n  return isLate ? \"Late\" : \"Open\";\n}",
        },
        Rewrite {
            languages: &[Dart],
            refused: "final label = isPaid ? 'Paid' : isLate ? 'Late' : 'Open';",
            write: "String labelOf(Invoice invoice) {\n  if (invoice.isPaid) return 'Paid';\n  return invoice.isLate ? 'Late' : 'Open';\n}",
        },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "const label = (isPaid ? first : second) ? \"Paid\" : \"Open\";" },
        Passing { languages: &[TypeScript, Tsx], code: "const label = isPaid ? labelOf(isLate ? first : second) : \"Open\";" },
        Passing { languages: &[Dart], code: "final label = isPaid ? labelOf(isLate ? first : second) : 'Open';" },
    ],
};

fn is_a_branch_of_a_ternary(ternary: Place) -> bool {
    let mut branch = ternary;
    while let Some(wrapper) = branch.parent().filter(|parent| parent.kind() == "parenthesized_expression") {
        branch = wrapper;
    }
    branch.parent().is_some_and(|parent| parent.kind() == TERNARY) && (branch.is_field("consequence") || branch.is_field("alternative"))
}

fn chained_ternaries_in(masked: &MaskedText) -> Vec<usize> {
    let mut ternary_counts = vec![0];
    let mut offsets = Vec::new();
    for token in DART_TOKEN.ranges_in(&masked.code) {
        let text = &masked.code[token.clone()];
        if matches!(text, "(" | "[" | "{") {
            ternary_counts.push(0);
            continue;
        }
        if matches!(text, ")" | "]" | "}") && ternary_counts.len() > 1 {
            ternary_counts.pop();
            continue;
        }
        let Some(ternary_count) = ternary_counts.last_mut() else {
            return offsets;
        };
        if !text.contains('?') {
            *ternary_count = 0;
            continue;
        }
        offsets.extend((*ternary_count > 0).then_some(token.start));
        *ternary_count += 1;
    }
    offsets
}
