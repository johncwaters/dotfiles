use crate::file_kind::FileKind;
use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Java, Kotlin, Php, Python, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

static BRACED: Pattern = Pattern::new(r"\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*(?:true|1|!\s*(?:false|0))\s*\)");
static BARE_WORD: Pattern = Pattern::new(r"\bwhile(?:\s+|(?=[(!]))(?:\(\s*)*(?:true|!\s*(?:\(\s*)*false(?:\s*\))*)(?:\s*\))*\s*[{:]");
static GO: Pattern = Pattern::new(r"\bfor\s+(?:true\s*|;\s*;\s*)?\{(?!\s*select\b)");
static PYTHON: Pattern = Pattern::new(r"\bwhile[ \t]+\(?(?:True|1|not[ \t]+(?:False|0))\)?[ \t]*:|\bin[ \t]+itertools\.count\(");
static LOOP_WORD: Pattern = Pattern::new(r"(?<![\w$.])(?:while|for)\b");
static SHELL: Pattern =
    Pattern::new(concat!(r"(?<![\w-])(?:while[ \t]+(?:true|:|\[\[?[ \t]*(\d+)[ \t]*-eq[ \t]*\1[ \t]*\]\]?|\[[ \t]*(['\x22]?)(\w+)\2[ \t]*=[ \t]*\2\3\2[ \t]*\])", r"|until[ \t]+false)",));
static SHELL_ARITHMETIC: Pattern = Pattern::new(concat!(
    r"(?<![\w-])(?:",
    r"while[ \t]*\(\(\s*(?:(?:!\s*!\s*)*[1-9]\d*|(?:!\s*!\s*)*!\s*0|(\d+)\s*==\s*\1)\s*\)\)",
    r"|until[ \t]*\(\(\s*(?:(?:!\s*!\s*)*0|(?:!\s*!\s*)*!\s*[1-9]\d*)\s*\)\)",
    r"|for[ \t]*\(\([^;)]*;\s*(?:(?:(?:!\s*!\s*)*[1-9]\d*|(?:!\s*!\s*)*!\s*0)\s*)?;",
    r")",
));
static SHELL_CONST_TRUE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:readonly|local|export)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=(true|:|1)(?=[ \t;#\n]|$)");
static SHELL_ASSIGN_ANY: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:readonly|local|export)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=");
static SHELL_WHILE_VAR: Pattern = Pattern::new(r"(?<![\w-])while[ \t]+(?:\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?|\[\s*\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?\s*=\s*(?:true|1)\s*\])");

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

fn shell_constant_loops(text: &str) -> Vec<usize> {
    let mut truthy: HashMap<&str, usize> = HashMap::new();
    for capture in SHELL_CONST_TRUE.captures_in(text) {
        *truthy.entry(capture.group(1)).or_default() += 1;
    }
    let mut total: HashMap<&str, usize> = HashMap::new();
    for capture in SHELL_ASSIGN_ANY.captures_in(text) {
        *total.entry(capture.group(1)).or_default() += 1;
    }
    let constant_true: HashSet<&str> = truthy.into_iter().filter(|(name, count)| total.get(name) == Some(count)).map(|(name, _)| name).collect();
    SHELL_WHILE_VAR
        .captures_in(text)
        .into_iter()
        .filter(|found| constant_true.contains(if !found.group(1).is_empty() { found.group(1) } else { found.group(2) }))
        .map(|found| found.range.start)
        .collect()
}

fn endless_loops_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets: BTreeSet<usize> = pattern_of(masked.language).ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    if masked.language == Shell {
        offsets.extend(shell_constant_loops(&masked.code));
        let arithmetic = SHELL_ARITHMETIC
            .ranges_in(masked.text)
            .into_iter()
            .filter(|found| masked.code[found.start..].starts_with("while") || masked.code[found.start..].starts_with("until") || masked.code[found.start..].starts_with("for"))
            .map(|found| found.start);
        offsets.extend(arithmetic);
    }
    offsets.into_iter().collect()
}

#[derive(Clone, PartialEq, Eq)]
enum LiteralValue {
    Bool(bool),
    Int(i64),
    Text(String),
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
    let text = node.text().trim();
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
    }
}

struct ScopedLiteral {
    scope: Range<usize>,
    value: Option<LiteralValue>,
}

fn enclosing_constant_scope(place: Place<'_>, language: Language) -> Range<usize> {
    let mut current = place.parent();
    while let Some(node) = current {
        let is_scope = if language == Python {
            matches!(node.kind(), "module" | "function_definition")
        } else {
            matches!(
                node.kind(),
                "program"
                    | "source_file"
                    | "statement_block"
                    | "block"
                    | "function_declaration"
                    | "function_item"
                    | "function_expression"
                    | "arrow_function"
                    | "method_definition"
                    | "method_declaration"
            )
        };
        if is_scope {
            return node.range();
        }
        current = node.parent();
    }
    place.range()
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

fn record_constant_binding<'source>(place: Place<'source>, language: Language, bindings: &mut HashMap<&'source str, Vec<ScopedLiteral>>) {
    let scope = enclosing_constant_scope(place, language);
    match place.kind() {
        "variable_declarator" | "let_declaration" | "const_item" | "static_item" | "const_spec" | "var_spec" => {
            if let Some(named) = place.field("name").or_else(|| place.field("pattern")).filter(|node| node.kind() == "identifier") {
                record_scoped_literal(bindings, named.text(), scope, place.field("value").and_then(literal_of));
            }
        }
        "assignment" | "short_var_declaration" => {
            let left = place.field("left").and_then(|node| if node.kind() == "identifier" { Some(node) } else { node.children().find(|child| child.kind() == "identifier") });
            let right = place.field("right").and_then(|node| if node.kind() == "expression_list" { node.children().find(|child| child.is_named()) } else { Some(node) });
            if let Some(named) = left {
                record_scoped_literal(bindings, named.text(), scope, right.and_then(literal_of));
            }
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
                invalidate_enclosing_literals(bindings, target.text(), place.start(), scope);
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

fn endless_tree_loops_in(tree: &SyntaxTree, language: Language) -> Vec<usize> {
    let masked = tree.masked_text(language);
    let pattern_ranges = pattern_of(language).ranges_in(&masked.code);
    let mut offsets: BTreeSet<usize> = pattern_ranges.iter().map(|found| found.end - 1).collect();
    let mut bindings: HashMap<&str, Vec<ScopedLiteral>> = HashMap::new();
    for place in tree.places() {
        record_constant_binding(place, language, &mut bindings);
    }
    for place in tree.places() {
        if let Some(condition) = loop_condition_of(place, language)
            && !pattern_ranges.iter().any(|found| found.start >= place.start() && found.start <= condition.range().end)
            && eval_constant_bool(condition, &bindings, place.start()) == Some(true)
        {
            offsets.insert(place.start());
        }
    }
    offsets.into_iter().collect()
}
