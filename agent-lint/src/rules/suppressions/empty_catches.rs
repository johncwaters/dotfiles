use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::{first_word_of, floor_boundary, is_word_byte};
use std::collections::{HashMap, HashSet};

const MAX_BINDING_BYTES: usize = 500;
const LANGUAGES_WITH_CATCH: [Language; 8] = [Language::TypeScript, Language::Tsx, Language::Dart, Language::Kotlin, Language::Swift, Language::Java, Language::CSharp, Language::Scala];

static CATCH_OPENING: Pattern = Pattern::new(r"^\s*(?:on\s+[\w.<>]+\s*(?=\{)|(?:on\s+[\w.<>]+\s+)?catch\b\s*)");
static EMPTY_BLOCK: Pattern = Pattern::new(r"^\s*\{[\s;]*\}");
static EMPTY_PROMISE_CATCH: Pattern = Pattern::new(concat!(
    r"\.catch\s*(?:\?\.\s*)?(?:<[^()]{0,80}>\s*)?\(\s*(?:\(\s*){0,3}",
    r"(?:(?:async\s*)?(?:\([^()]*\)(?:\s*:[^=]{0,80})?|[\w$]+)\s*=>\s*(?:\{(?:\s|;|\breturn\b)*\}|undefined\b|void\s+0\b)",
    r"|(?:async\s+)?function\b[^(){}]*\([^()]*\)\s*(?::[^{]{0,80})?\{(?:\s|;|\breturn\b)*\}|noop\b)",
    r"(?:\s*\)(?:\s*as\b[^;{}]{0,80}?)?){0,3}\s*,?\s*\)",
));

fn opens_a_guarded_block(before_brace: &str) -> bool {
    let before = before_brace.trim_end();
    let word_start = before.bytes().rposition(|byte| !is_word_byte(byte)).map_or(0, |index| index + 1);
    matches!(first_word_of(&before[word_start..]), "try" | "do") && !before[..word_start].ends_with(['$', '.'])
}

fn end_of_binding(after_catch: &str) -> Option<usize> {
    if !after_catch.starts_with('(') {
        return Some(0);
    }
    let mut depth = 0_usize;
    for (index, byte) in after_catch[..floor_boundary(after_catch, MAX_BINDING_BYTES)].bytes().enumerate() {
        depth = match byte {
            b'(' => depth + 1,
            b')' => depth - 1,
            _ => depth,
        };
        if depth == 0 {
            return Some(index + 1);
        }
    }
    None
}

fn empty_handler_after(code: &str, block_end: usize) -> Option<usize> {
    let opening_end = block_end + CATCH_OPENING.first_in(&code[block_end..])?.end;
    let binding_end = opening_end + end_of_binding(&code[opening_end..])?;
    EMPTY_BLOCK.matches(&code[binding_end..]).then_some(opening_end - 1)
}

fn empty_catch_blocks_in(code: &str) -> Vec<usize> {
    let mut open_blocks = Vec::new();
    let mut found = Vec::new();
    for (index, byte) in code.bytes().enumerate() {
        match byte {
            b'{' => open_blocks.push(opens_a_guarded_block(&code[..index])),
            b'}' if open_blocks.pop() == Some(true) => found.extend(empty_handler_after(code, index + 1)),
            _ => {}
        }
    }
    found
}

pub fn empty_catches_in(masked: &MaskedText) -> Vec<usize> {
    let code = masked.code.as_str();
    if !LANGUAGES_WITH_CATCH.contains(&masked.language) || !(code.contains("catch") || code.contains("on ")) {
        return Vec::new();
    }
    let promise_catches = EMPTY_PROMISE_CATCH.ranges_in(code).into_iter().map(|call| call.start + 1);
    empty_catch_blocks_in(code).into_iter().chain(promise_catches).collect()
}

fn unwrap_script_expr(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "as_expression" | "satisfies_expression" | "non_null_expression" | "type_assertion");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn is_noop_script_value(expression: Place<'_>) -> bool {
    let node = unwrap_script_expr(expression);
    match node.kind() {
        "undefined" => true,
        "identifier" => node.text() == "undefined",
        "unary_expression" => node.operator() == Some("void") && node.field("argument").is_some_and(|argument| !argument.within().any(|part| part.kind() == "call_expression")),
        _ => false,
    }
}

fn is_noop_script_statement(statement: Place<'_>, is_return_noop: bool) -> bool {
    match statement.kind() {
        "empty_statement" | "comment" => true,
        "return_statement" if is_return_noop => statement.children().find(|child| child.is_named()).is_none_or(is_noop_script_value),
        "expression_statement" => statement.children().find(|child| child.is_named()).is_some_and(|expr| expr.kind() == "identifier" || is_noop_script_value(expr)),
        _ => false,
    }
}

fn is_noop_script_block(block: Place<'_>, is_return_noop: bool) -> bool {
    block.children().filter(|child| child.is_named()).all(|statement| is_noop_script_statement(statement, is_return_noop))
}

fn is_noop_script_handler(expression: Place<'_>, noop_names: &HashSet<&str>, noop_members: &HashMap<&str, HashSet<&str>>) -> bool {
    let mut node = unwrap_script_expr(expression);
    if node.kind() == "call_expression"
        && let Some(callee) = node.field("function").map(unwrap_script_expr)
        && callee.kind() == "member_expression"
        && callee.field("property").is_some_and(|prop| prop.text() == "bind")
        && let Some(bound) = callee.field("object")
    {
        node = unwrap_script_expr(bound);
    }
    match node.kind() {
        "arrow_function" | "function_expression" => node.field("body").is_some_and(|body| if body.kind() == "statement_block" { is_noop_script_block(body, true) } else { is_noop_script_value(body) }),
        "identifier" => node.text() == "noop" || noop_names.contains(node.text()),
        "member_expression" => {
            if node.text().replace(' ', "") == "Function.prototype" {
                return true;
            }
            let receiver = node.field("object").map(Place::text).unwrap_or_default();
            let property = node.field("property").map(Place::text).unwrap_or_default();
            property == "noop" || noop_members.get(receiver).is_some_and(|methods| methods.contains(property))
        }
        "new_expression" | "call_expression" => {
            let callee = node.field("constructor").or_else(|| node.field("function")).map(Place::text);
            let arguments: Vec<Place> = node.field("arguments").map(|list| list.children().filter(|child| child.is_named()).collect()).unwrap_or_default();
            callee == Some("Function") && arguments.iter().all(|argument| matches!(argument.text().trim(), "''" | "\"\"" | "``"))
        }
        _ => false,
    }
}

fn record_noop_object_members<'tree>(owner: &'tree str, object: Place<'tree>, names: &HashSet<&'tree str>, members: &mut HashMap<&'tree str, HashSet<&'tree str>>) {
    for entry in object.children().filter(|child| child.is_named()) {
        let method_key = match entry.kind() {
            "method_definition" => entry.field("body").is_some_and(|body| is_noop_script_block(body, true)).then(|| entry.field("name")).flatten(),
            "pair" => entry.field("value").is_some_and(|value| is_noop_script_handler(value, names, members)).then(|| entry.field("key")).flatten(),
            _ => None,
        };
        if let Some(key) = method_key {
            members.entry(owner).or_default().insert(key.text().trim_matches(['"', '\'']));
        }
    }
}

fn collect_noop_bindings<'tree>(tree: &'tree SyntaxTree<'tree>) -> (HashSet<&'tree str>, HashMap<&'tree str, HashSet<&'tree str>>) {
    let mut names = HashSet::new();
    let mut members: HashMap<&str, HashSet<&str>> = HashMap::new();
    for place in tree.places() {
        if place.kind() == "function_declaration"
            && let (Some(name), Some(body)) = (place.field("name"), place.field("body"))
            && is_noop_script_block(body, true)
        {
            names.insert(name.text());
        }
        if place.kind() == "variable_declarator"
            && let (Some(name), Some(value)) = (place.field("name").filter(|node| node.kind() == "identifier"), place.field("value"))
        {
            let inner = unwrap_script_expr(value);
            if is_noop_script_handler(inner, &names, &members) {
                names.insert(name.text());
            }
            if inner.kind() == "object" {
                record_noop_object_members(name.text(), inner, &names, &mut members);
            }
        }
    }
    (names, members)
}

fn handler_slot_of_promise_call(callee: Place<'_>) -> Option<usize> {
    let method = match callee.kind() {
        "member_expression" => callee.field("property").map(Place::text),
        "subscript_expression" => callee.field("index").map(|index| index.text().trim_matches(['"', '\'', '`'])),
        _ => None,
    }?;
    match method {
        "catch" => Some(0),
        "then" => Some(1),
        _ => None,
    }
}

pub fn noop_handlers_in_script(tree: &SyntaxTree) -> Vec<usize> {
    let (noop_names, noop_members) = collect_noop_bindings(tree);
    let mut offsets = Vec::new();
    for place in tree.places() {
        if place.kind() == "catch_clause"
            && let Some(body) = place.field("body")
            && is_noop_script_block(body, false)
        {
            offsets.push(place.start());
        }
        if place.kind() == "call_expression"
            && let Some(slot) = place.field("function").map(unwrap_script_expr).and_then(handler_slot_of_promise_call)
            && let Some(arguments) = place.field("arguments")
            && let Some(handler) = arguments.children().filter(|child| child.is_named()).nth(slot)
            && is_noop_script_handler(handler, &noop_names, &noop_members)
        {
            offsets.push(place.start());
        }
    }
    offsets
}

fn is_noop_python_statement(statement: Place<'_>) -> bool {
    match statement.kind() {
        "pass_statement" | "comment" => true,
        "expression_statement" => statement.children().find(|child| child.is_named()).is_some_and(|expr| matches!(expr.kind(), "ellipsis" | "none" | "identifier" | "string" | "integer")),
        _ => false,
    }
}

pub fn noop_handlers_in_python(tree: &SyntaxTree) -> Vec<usize> {
    let mut offsets = Vec::new();
    for place in tree.places().filter(|place| place.kind() == "except_clause") {
        let Some(body) = place.children().find(|child| child.kind() == "block") else {
            continue;
        };
        let statements: Vec<Place> = body.children().filter(|child| child.is_named()).collect();
        if !statements.is_empty() && statements.iter().all(|stmt| is_noop_python_statement(*stmt)) {
            offsets.push(place.start());
        }
    }
    offsets
}

fn is_noop_rust_body(body: Place<'_>) -> bool {
    let trimmed = body.text().trim();
    if matches!(trimmed, "{}" | "()" | "{ () }" | "{ ; }") {
        return true;
    }
    if body.kind() == "block" {
        return body.children().filter(|child| child.is_named()).all(|stmt| matches!(stmt.kind(), "unit_expression" | "line_comment" | "block_comment") || stmt.text().trim() == "()");
    }
    false
}

pub fn noop_handlers_in_rust(tree: &SyntaxTree) -> Vec<usize> {
    let mut offsets = Vec::new();
    for place in tree.places() {
        if place.kind() == "if_expression"
            && place.field("condition").is_some_and(|cond| cond.kind() == "let_condition" && cond.text().contains("Err("))
            && place.field("consequence").is_some_and(is_noop_rust_body)
        {
            offsets.push(place.start());
        }
        if place.kind() == "match_arm" && place.field("pattern").is_some_and(|pattern| pattern.text().contains("Err(")) && place.field("value").is_some_and(is_noop_rust_body) {
            offsets.push(place.start());
        }
        if place.kind() == "call_expression"
            && let Some(callee) = place.field("function").filter(|node| node.kind() == "field_expression")
            && callee.field("field").is_some_and(|field| matches!(field.text(), "map_err" | "unwrap_or_else"))
            && let Some(closure) = place.field("arguments").and_then(|args| args.children().find(|child| child.kind() == "closure_expression"))
            && closure.field("body").is_some_and(is_noop_rust_body)
        {
            offsets.push(place.start());
        }
    }
    offsets
}
