mod shell;

use crate::file_kind::FileKind;
use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Java, Kotlin, Php, Python, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};
use shell::{shell_arithmetic_loops, shell_constant_loops, shell_test_loops};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

static BRACED: Pattern = Pattern::new(r"\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*(?:true|1|!\s*(?:false|0))\s*\)");
static BARE_WORD: Pattern = Pattern::new(r"\bwhile(?:\s+|(?=[(!]))(?:\(\s*)*(?:true|!\s*(?:\(\s*)*false(?:\s*\))*)(?:\s*\))*\s*[{:]");
static GO: Pattern = Pattern::new(r"\bfor\s+(?:true\s*|;\s*;\s*)?\{(?!\s*select\b)");
static PYTHON: Pattern = Pattern::new(r"\bwhile[ \t]+\(?(?:True|1|not[ \t]+(?:False|0))\)?[ \t]*:|\bin[ \t]+itertools\.count\(");
static LOOP_WORD: Pattern = Pattern::new(r"(?<![\w$.])(?:while|for)\b");
static SHELL: Pattern = Pattern::new(r"(?<![\w-])(?:while[ \t]+(?:true|:)|until[ \t]+false)");

pub const ENDLESS_LOOPS: Rule = Rule {
    id: "no-endless-loops",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "loop with no end condition", many: "loops with no end condition" },
    why: "the header says it never ends, so a reader has to find the way out in the body, and a missed one hangs the program",
    instead: "iterate the collection, stream or async iterator that feeds the loop, put the real end condition in the header, or cap the attempts",
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: |tree| endless_tree_loops_in(tree, TypeScript) },
        Check::Tree { languages: &[Python], offsets: |tree| endless_tree_loops_in(tree, Python) },
        Check::Tree { languages: &[Rust], offsets: |tree| endless_tree_loops_in(tree, Rust) },
        Check::Tree { languages: &[Go], offsets: |tree| endless_tree_loops_in(tree, Go) },
        Check::Text { languages: &[Dart, Java, C, CSharp, Kotlin, Php, Scala, Swift, GdScript, Shell], offsets: endless_loops_in },
        Check::Linter(Linted::second_reading_by(Linter::Oxlint, &["eslint(no-constant-condition)"]).on_lines(|line| is_a_loop(line) && !BRACED.matches(line))),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(for-direction)"])),
        Check::Linter(Linted::second_reading_by(Linter::Clippy, &["clippy::infinite_loop"]).at_the_commit()),
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "while (true) {\n  const line = await reader.next();\n  if (line === null) break;\n  show(line);\n}",
            write: "for await (const line of reader) {\n  show(line);\n}",
        },
        Rewrite { languages: &[TypeScript, Tsx], refused: "for (let i = 0; i < rows.length; i--) show(rows[i]);", write: "for (let i = 0; i < rows.length; i++) show(rows[i]);" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "while (\"open\") show(queue.next());", write: "while (queue.isOpen) show(queue.next());" },
        Rewrite {
            languages: &[Dart, Java, C, CSharp, Kotlin, Php, Scala],
            refused: "while (true) { if (queue.isEmpty()) { break; } show(queue.next()); }",
            write: "while (!queue.isEmpty()) { show(queue.next()); }",
        },
        Rewrite {
            languages: &[Rust],
            refused: "fn show_all(queue: &mut Queue) {\n    while true {\n        show(queue.next());\n    }\n}",
            write: "fn show_all(queue: &mut Queue) {\n    while let Some(line) = queue.next() {\n        show(line);\n    }\n}",
        },
        Rewrite { languages: &[Swift], refused: "while true { show(queue.next()) }", write: "while let line = queue.next() { show(line) }" },
        Rewrite { languages: &[GdScript], refused: "while true:\n\tshow(queue.pop_front())", write: "while not queue.is_empty():\n\tshow(queue.pop_front())" },
        Rewrite {
            languages: &[Go],
            refused: "package deck\n\nfunc showAll(lines chan string) {\n\tfor {\n\t\tshow(<-lines)\n\t}\n}",
            write: "package deck\n\nfunc showAll(lines chan string) {\n\tfor line := range lines {\n\t\tshow(line)\n\t}\n}",
        },
        Rewrite { languages: &[Shell], refused: "while true; do\n  read -r line || break\n  show \"$line\"\ndone", write: "while read -r line; do\n  show \"$line\"\ndone" },
        Rewrite { languages: &[Shell], refused: "for ((;;)); do\n  read -r line || break\n  show \"$line\"\ndone", write: "while read -r line; do\n  show \"$line\"\ndone" },
        Rewrite { languages: &[Python], refused: "while True:\n    show(queue.popleft())", write: "while queue:\n    show(queue.popleft())" },
    ],
    passing: &[Passing {
        languages: &[Go],
        code: "package deck\n\nfunc listen(lines, done chan string) {\n\tfor {\n\t\tselect {\n\t\tcase line := <-lines:\n\t\t\tshow(line)\n\t\tcase <-done:\n\t\t\treturn\n\t\t}\n\t}\n}",
    }],
};

pub fn is_a_loop(line: &str) -> bool {
    LOOP_WORD.matches(line)
}

fn pattern_of(language: Language) -> &'static Pattern {
    match language {
        Python => &PYTHON,
        Go => &GO,
        Shell => &SHELL,
        Rust | Swift | GdScript => &BARE_WORD,
        _ => &BRACED,
    }
}

fn endless_loops_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets: BTreeSet<usize> = pattern_of(masked.language).ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    if masked.language == Shell {
        offsets.extend(shell_constant_loops(&masked.code));
        offsets.extend(shell_test_loops(masked));
        offsets.extend(shell_arithmetic_loops(masked));
    }
    offsets.into_iter().collect()
}

#[derive(Clone, PartialEq, Eq)]
enum LiteralValue {
    Bool(bool),
    Int(i64),
    Text(String),
    LongNonEmptyText,
}

fn is_long_string_literal(node: Place<'_>, raw: &str) -> bool {
    let is_string_kind = matches!(node.kind(), "string" | "string_literal" | "interpreted_string_literal" | "raw_string_literal")
        || (node.kind() == "template_string" && !node.children().any(|child| child.kind() == "template_substitution"));
    if !is_string_kind {
        return false;
    }
    let bytes = raw.as_bytes();
    let is_f_string = matches!(bytes.first(), Some(b'f' | b'F')) || matches!(bytes.get(..2), Some(b"rf" | b"fr" | b"rF" | b"Fr" | b"RF" | b"FR" | b"fR" | b"Rf"));
    !is_f_string && bytes.last().is_some_and(|byte| matches!(byte, b'"' | b'\'' | b'`'))
}

fn unwrap_condition(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "parenthesized_value");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn literal_of(place: Place<'_>) -> Option<LiteralValue> {
    let node = unwrap_condition(place);
    let raw = node.text();
    if raw.len() > 256 {
        return is_long_string_literal(node, raw).then_some(LiteralValue::LongNonEmptyText);
    }
    let text = raw.trim();
    match text {
        "true" | "True" => Some(LiteralValue::Bool(true)),
        "false" | "False" => Some(LiteralValue::Bool(false)),
        _ => {
            if let Ok(number) = text.replace('_', "").parse::<i64>() {
                return Some(LiteralValue::Int(number));
            }
            if text.len() >= 2 && matches!(text.as_bytes()[0], b'"' | b'\'') && text.as_bytes()[text.len() - 1] == text.as_bytes()[0] {
                return Some(LiteralValue::Text(text[1..text.len() - 1].to_owned()));
            }
            None
        }
    }
}

fn eval_comparison(operator: &str, left: LiteralValue, right: LiteralValue) -> Option<bool> {
    if matches!(left, LiteralValue::LongNonEmptyText) || matches!(right, LiteralValue::LongNonEmptyText) {
        return None;
    }
    match operator {
        "==" | "===" => Some(left == right),
        "!=" | "!==" => Some(left != right),
        "<" => match (left, right) {
            (LiteralValue::Int(first), LiteralValue::Int(second)) => Some(first < second),
            _ => None,
        },
        "<=" => match (left, right) {
            (LiteralValue::Int(first), LiteralValue::Int(second)) => Some(first <= second),
            _ => None,
        },
        ">" => match (left, right) {
            (LiteralValue::Int(first), LiteralValue::Int(second)) => Some(first > second),
            _ => None,
        },
        ">=" => match (left, right) {
            (LiteralValue::Int(first), LiteralValue::Int(second)) => Some(first >= second),
            _ => None,
        },
        _ => None,
    }
}

fn truth_of(literal: &LiteralValue) -> bool {
    match literal {
        LiteralValue::Bool(truth) => *truth,
        LiteralValue::Int(number) => *number != 0,
        LiteralValue::Text(text) => !text.is_empty(),
        LiteralValue::LongNonEmptyText => true,
    }
}

struct ScopedLiteral {
    scope: Range<usize>,
    value: Option<LiteralValue>,
}

fn is_constant_scope(kind: &str, language: Language) -> bool {
    if language == Python {
        return matches!(kind, "module" | "function_definition");
    }
    matches!(
        kind,
        "program" | "source_file" | "statement_block" | "block" | "function_declaration" | "function_item" | "function_expression" | "arrow_function" | "method_definition" | "method_declaration"
    )
}

fn lookup_literal<'a>(bindings: &'a HashMap<&str, Vec<ScopedLiteral>>, name: &str, offset: usize) -> Option<&'a LiteralValue> {
    let entries = bindings.get(name)?;
    let mut best: Option<(usize, Option<&LiteralValue>)> = None;
    for entry in entries {
        if !entry.scope.contains(&offset) {
            continue;
        }
        let span = entry.scope.end - entry.scope.start;
        if best.is_none_or(|(best_span, best_val)| span < best_span || (span == best_span && best_val.is_some() && entry.value.is_none())) {
            best = Some((span, entry.value.as_ref()));
        }
    }
    best.and_then(|(_, value)| value)
}

fn record_scoped_literal<'source>(bindings: &mut HashMap<&'source str, Vec<ScopedLiteral>>, name: &'source str, scope: Range<usize>, value: Option<LiteralValue>) {
    let entries = bindings.entry(name).or_default();
    if let Some(existing) = entries.iter_mut().find(|entry| entry.scope == scope) {
        existing.value = None;
        return;
    }
    entries.push(ScopedLiteral { scope, value });
}

fn eval_atom_bool(node: Place<'_>, bindings: &HashMap<&str, Vec<ScopedLiteral>>, offset: usize) -> Option<bool> {
    if let Some(literal) = literal_of(node) {
        return Some(truth_of(&literal));
    }
    if node.kind() == "identifier" {
        return lookup_literal(bindings, node.text(), offset).map(truth_of);
    }
    if !matches!(node.kind(), "binary_expression" | "comparison_operator") {
        return None;
    }
    let named: Vec<Place> = node.children().filter(|child| child.is_named()).collect();
    let operator = (named.len() == 2).then(|| node.operator().or_else(|| node.children().find(|child| !child.is_named()).map(Place::text))).flatten()?;
    let left = literal_of(named[0]).or_else(|| (named[0].kind() == "identifier").then(|| lookup_literal(bindings, named[0].text(), offset).cloned()).flatten())?;
    let right = literal_of(named[1]).or_else(|| (named[1].kind() == "identifier").then(|| lookup_literal(bindings, named[1].text(), offset).cloned()).flatten())?;
    eval_comparison(operator, left, right)
}

fn logical_operator_of(node: Place<'_>) -> Option<(Place<'_>, &str, Place<'_>)> {
    if !matches!(node.kind(), "binary_expression" | "boolean_operator") {
        return None;
    }
    let operator = node.operator().or_else(|| node.children().find(|child| !child.is_named()).map(Place::text))?;
    if !matches!(operator, "&&" | "||" | "and" | "or") {
        return None;
    }
    let named: Vec<Place> = node.children().filter(|child| child.is_named()).collect();
    (named.len() == 2).then(|| (named[0], operator, named[1]))
}

enum BoolStep<'source> {
    Eval(Place<'source>),
    Negate,
    Combine(&'static str),
}

fn step_eval_node<'source>(raw: Place<'source>, stack: &mut Vec<BoolStep<'source>>, values: &mut Vec<bool>, bindings: &HashMap<&str, Vec<ScopedLiteral>>, offset: usize) -> Option<()> {
    let node = unwrap_condition(raw);
    let is_not = matches!(node.kind(), "unary_expression" | "not_operator") && matches!(node.operator().or_else(|| node.first_child().map(Place::text)), Some("!" | "not"));
    if is_not {
        let operand = node.field("argument").or_else(|| node.children().find(|child| child.is_named()))?;
        stack.push(BoolStep::Negate);
        stack.push(BoolStep::Eval(operand));
        return Some(());
    }
    if let Some((left, operator, right)) = logical_operator_of(node) {
        stack.push(BoolStep::Combine(if matches!(operator, "&&" | "and") { "&&" } else { "||" }));
        stack.push(BoolStep::Eval(right));
        stack.push(BoolStep::Eval(left));
        return Some(());
    }
    values.push(eval_atom_bool(node, bindings, offset)?);
    Some(())
}

fn eval_constant_bool(expression: Place<'_>, bindings: &HashMap<&str, Vec<ScopedLiteral>>, offset: usize) -> Option<bool> {
    let mut stack = vec![BoolStep::Eval(expression)];
    let mut values: Vec<bool> = Vec::new();
    for _ in 0..64 {
        let Some(step) = stack.pop() else {
            return (values.len() == 1).then(|| values[0]);
        };
        match step {
            BoolStep::Negate => {
                let top = values.pop()?;
                values.push(!top);
            }
            BoolStep::Combine(operator) => {
                let right = values.pop()?;
                let left = values.pop()?;
                values.push(if operator == "&&" { left && right } else { left || right });
            }
            BoolStep::Eval(raw) => step_eval_node(raw, &mut stack, &mut values, bindings, offset)?,
        }
    }
    None
}

fn invalidate_enclosing_literals<'source>(bindings: &mut HashMap<&'source str, Vec<ScopedLiteral>>, name: &'source str, offset: usize, scope: Range<usize>) {
    let entries = bindings.entry(name).or_default();
    let mut has_invalidated = false;
    for entry in entries.iter_mut() {
        if entry.scope.contains(&offset) {
            entry.value = None;
            has_invalidated = true;
        }
    }
    if !has_invalidated {
        entries.push(ScopedLiteral { scope, value: None });
    }
}

fn single_identifier_of(node: Place<'_>) -> Option<Place<'_>> {
    if node.kind() == "identifier" {
        return Some(node);
    }
    let mut named = node.children().filter(|child| child.is_named());
    let first = named.next()?;
    (first.kind() == "identifier" && named.next().is_none()).then_some(first)
}

fn invalidate_target_identifiers<'source>(target: Place<'source>, offset: usize, scope: Range<usize>, bindings: &mut HashMap<&'source str, Vec<ScopedLiteral>>) {
    let mut pending = vec![target];
    for _ in 0..64 {
        let Some(node) = pending.pop() else {
            return;
        };
        if matches!(node.kind(), "identifier" | "shorthand_property_identifier_pattern" | "shorthand_field_identifier") {
            invalidate_enclosing_literals(bindings, node.text(), offset, scope.clone());
            continue;
        }
        if matches!(node.kind(), "pair_pattern" | "field_pattern" | "field_initializer" | "assignment_pattern" | "object_assignment_pattern") {
            pending.extend(node.field("value").or_else(|| node.field("pattern")).or_else(|| node.field("left")));
            continue;
        }
        if matches!(
            node.kind(),
            "expression_list"
                | "pattern_list"
                | "tuple_pattern"
                | "list_pattern"
                | "array_pattern"
                | "object_pattern"
                | "rest_pattern"
                | "tuple_expression"
                | "array_expression"
                | "struct_expression"
                | "field_initializer_list"
                | "shorthand_field_initializer"
                | "slice_pattern"
                | "struct_pattern"
                | "tuple_struct_pattern"
                | "mut_pattern"
                | "parenthesized_expression"
                | "list_splat_pattern"
        ) {
            pending.extend(node.children().filter(|child| child.is_named()));
        }
    }
}

fn record_constant_binding<'source>(place: Place<'source>, scope: Range<usize>, bindings: &mut HashMap<&'source str, Vec<ScopedLiteral>>) {
    match place.kind() {
        "variable_declarator" | "let_declaration" | "const_item" | "static_item" | "const_spec" | "var_spec" => {
            if let Some(named) = place.field("name").or_else(|| place.field("pattern")).filter(|node| node.kind() == "identifier") {
                record_scoped_literal(bindings, named.text(), scope, place.field("value").and_then(literal_of));
            }
        }
        "assignment" | "short_var_declaration" => {
            let Some(left) = place.field("left") else {
                return;
            };
            let right = place.field("right").and_then(|node| if node.kind() == "expression_list" { node.children().find(|child| child.is_named()) } else { Some(node) });
            if let Some(named) = single_identifier_of(left) {
                record_scoped_literal(bindings, named.text(), scope, right.and_then(literal_of));
                return;
            }
            invalidate_target_identifiers(left, place.start(), scope, bindings);
        }
        "assignment_expression"
        | "augmented_assignment_expression"
        | "augmented_assignment"
        | "compound_assignment_expr"
        | "assignment_statement"
        | "update_expression"
        | "inc_statement"
        | "dec_statement" => {
            if let Some(target) = place.field("left").or_else(|| place.field("argument")).or_else(|| place.children().find(|child| child.kind() == "identifier")) {
                invalidate_target_identifiers(target, place.start(), scope, bindings);
            }
        }
        _ => {}
    }
}

fn loop_condition_of(place: Place<'_>, language: Language) -> Option<Place<'_>> {
    match place.kind() {
        "while_statement" | "do_statement" | "while_expression" => place.field("condition"),
        "for_statement" if language == Go => place.field("condition").or_else(|| place.children().find(|child| child.is_named() && !matches!(child.kind(), "block" | "for_clause" | "range_clause"))),
        "for_statement" => place.field("condition"),
        _ => None,
    }
}

fn has_pattern_match_in(pattern_ranges: &[Range<usize>], start: usize, end: usize) -> bool {
    let index = pattern_ranges.partition_point(|found| found.start < start);
    pattern_ranges.get(index).is_some_and(|found| found.start <= end)
}

fn endless_tree_loops_in(tree: &SyntaxTree, language: Language) -> Vec<usize> {
    let masked = tree.masked_text(language);
    let mut pattern_ranges = pattern_of(language).ranges_in(&masked.code);
    pattern_ranges.sort_unstable_by_key(|found| found.start);
    let mut offsets: BTreeSet<usize> = pattern_ranges.iter().map(|found| found.end - 1).collect();
    let loops: Vec<(usize, Place)> = tree
        .places()
        .filter_map(|place| loop_condition_of(place, language).map(|condition| (place.start(), condition)))
        .filter(|(start, condition)| !has_pattern_match_in(&pattern_ranges, *start, condition.range().end))
        .collect();
    if loops.is_empty() {
        return offsets.into_iter().collect();
    }
    let mut bindings: HashMap<&str, Vec<ScopedLiteral>> = HashMap::new();
    let mut scopes: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        while scopes.pop_if(|scope| scope.end <= place.start()).is_some() {}
        let current_scope = scopes.last().cloned().unwrap_or_else(|| place.range());
        record_constant_binding(place, current_scope, &mut bindings);
        if is_constant_scope(place.kind(), language) {
            scopes.push(place.range());
        }
    }
    for (start, condition) in loops {
        if eval_constant_bool(condition, &bindings, start) == Some(true) {
            offsets.insert(start);
        }
    }
    offsets.into_iter().collect()
}
