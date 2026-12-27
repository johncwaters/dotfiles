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

fn unwrap_pattern_modifiers(mut pattern: Place<'_>) -> Place<'_> {
    for _ in 0..8 {
        if matches!(pattern.kind(), "mut_pattern" | "ref_pattern" | "reference_pattern") {
            let Some(inner) = pattern.children().find(|child| child.is_named() || child.kind() == "_") else {
                break;
            };
            pattern = inner;
            continue;
        }
        if pattern.kind() == "captured_pattern" {
            let Some(inner) = pattern.children().filter(|child| child.is_named() || child.kind() == "_").nth(1) else {
                break;
            };
            pattern = inner;
            continue;
        }
        break;
    }
    pattern
}

fn is_enum_variant_type(type_text: &str) -> bool {
    let mut segments = type_text.trim().rsplit("::");
    let Some(variant) = segments.next() else {
        return false;
    };
    let Some(owner) = segments.next() else {
        return false;
    };
    variant.starts_with(|ch: char| ch.is_ascii_uppercase()) && owner.starts_with(|ch: char| ch.is_ascii_uppercase())
}

fn is_leaf_catchall(pattern: Place<'_>) -> bool {
    let current = unwrap_pattern_modifiers(pattern);
    match current.kind() {
        "_" | "wildcard_pattern" | "remaining_field_pattern" => true,
        "identifier" => current.text().starts_with(|ch: char| ch == '_' || ch.is_ascii_lowercase()),
        _ => false,
    }
}

fn is_catchall_struct_pattern(struct_pat: Place<'_>) -> bool {
    if struct_pat.field("type").is_some_and(|node| is_enum_variant_type(node.text())) {
        return false;
    }
    let fields: Vec<Place<'_>> = struct_pat.children().filter(|child| child.kind() == "field_pattern").collect();
    fields.iter().all(|field| field.field("pattern").is_none_or(is_leaf_catchall))
}

fn is_catchall_pattern(pattern: Place<'_>) -> bool {
    let mut pending = vec![pattern];
    for _ in 0..64 {
        let Some(node) = pending.pop() else {
            return false;
        };
        let current = unwrap_pattern_modifiers(node);
        if is_leaf_catchall(current) {
            return true;
        }
        if current.kind() == "or_pattern" {
            pending.extend(current.children().filter(|child| child.is_named() || child.kind() == "_"));
            continue;
        }
        if current.kind() == "struct_pattern" && is_catchall_struct_pattern(current) {
            return true;
        }
    }
    false
}

fn top_level_or_branches<'tree>(match_pattern: Place<'tree>) -> Vec<Place<'tree>> {
    let mut branches = Vec::new();
    let Some(root) = match_pattern.children().find(|child| child.is_named() || child.kind() == "_") else {
        return branches;
    };
    let mut pending = vec![root];
    for _ in 0..32 {
        let Some(current) = pending.pop() else {
            break;
        };
        if current.kind() == "or_pattern" {
            pending.extend(current.children().filter(|child| child.is_named() || child.kind() == "_"));
            continue;
        }
        branches.push(current);
    }
    branches
}

fn bound_error_identifiers<'tree>(error_pattern: Place<'tree>) -> Vec<&'tree str> {
    let mut names = Vec::new();
    for (seen, node) in error_pattern.within().enumerate() {
        if seen >= 64 {
            break;
        }
        if node.kind() == "identifier" && !node.is_field("type") && node.text() != "_" && node.text().starts_with(|ch: char| ch == '_' || ch.is_ascii_lowercase()) {
            names.push(node.text());
        }
    }
    names
}

fn guard_uses_any_binding(condition: Place<'_>, bound_names: &[&str]) -> bool {
    if bound_names.is_empty() {
        return false;
    }
    for (seen, node) in condition.within().enumerate() {
        if seen >= 128 {
            return false;
        }
        if node.kind() == "identifier" && bound_names.contains(&node.text()) {
            return true;
        }
    }
    false
}

fn is_specific_error_pattern(pattern: Place<'_>) -> bool {
    let branches = top_level_or_branches(pattern);
    if branches.is_empty() {
        return false;
    }
    let mut has_catchall_branch = false;
    let mut bound_names = Vec::new();
    for branch in branches {
        let unwrapped = unwrap_pattern_modifiers(branch);
        if unwrapped.kind() != "tuple_struct_pattern" || !unwrapped.field("type").is_some_and(|kind| kind.text() == "Err" || kind.text().ends_with("::Err")) {
            return false;
        }
        let args: Vec<Place<'_>> = unwrapped.children().filter(|child| (child.is_named() || child.kind() == "_") && !child.is_field("type")).collect();
        if args.is_empty() || args.iter().any(|arg| is_catchall_pattern(*arg)) {
            has_catchall_branch = true;
            bound_names.extend(bound_error_identifiers(unwrapped));
        }
    }
    if !has_catchall_branch {
        return true;
    }
    pattern.field("condition").is_some_and(|cond| guard_uses_any_binding(cond, &bound_names))
}

fn is_discard_let(statement: Place<'_>) -> bool {
    statement.kind() == "let_declaration" && statement.field("pattern").is_some_and(|pat| pat.text().trim() == "_")
}

fn is_swallowing_ok_body(body: Place<'_>) -> bool {
    let mut current = body;
    for _ in 0..8 {
        if current.kind() == "block" {
            let active: Vec<Place<'_>> = current.children().filter(|child| child.is_named() && !matches!(child.kind(), "line_comment" | "block_comment") && !is_discard_let(*child)).collect();
            if active.is_empty() {
                return true;
            }
            if active.len() != 1 {
                return false;
            }
            current = active[0];
            continue;
        }
        if matches!(current.kind(), "expression_statement" | "return_expression" | "parenthesized_expression") {
            let Some(inner) = current.children().find(|child| child.is_named()) else {
                return true;
            };
            current = inner;
            continue;
        }
        break;
    }
    match current.kind() {
        "unit_expression" => true,
        "identifier" => current.text() == "None",
        "scoped_identifier" => current.text().ends_with("::None"),
        "call_expression" => current.field("function").is_some_and(|func| func.text() == "Ok" || func.text().ends_with("::Ok")),
        _ => false,
    }
}

fn arm_handles_remaining_errors(arm: Place<'_>) -> bool {
    let Some(pattern) = arm.field("pattern") else {
        return false;
    };
    let Some(value) = arm.field("value") else {
        return false;
    };
    if pattern.field("condition").is_some() || is_noop_rust_body(value) || is_swallowing_ok_body(value) {
        return false;
    }
    if pattern.text().contains("Err(") {
        return true;
    }
    pattern.children().find(|child| child.is_named() || child.kind() == "_").is_some_and(is_catchall_pattern)
}

fn arm_is_catchall_error_handler(arm: Place<'_>) -> bool {
    arm_handles_remaining_errors(arm) && arm.field("pattern").is_some_and(|pattern| !is_specific_error_pattern(pattern))
}

fn collect_noop_match_arms(match_block: Place<'_>, offsets: &mut Vec<usize>) {
    let arms: Vec<Place<'_>> = match_block.children().filter(|child| child.kind() == "match_arm").collect();
    let last_catchall_start = arms.iter().rev().find(|arm| arm_is_catchall_error_handler(**arm)).map(|arm| arm.start());
    let has_error_handler = arms.iter().any(|arm| arm_handles_remaining_errors(*arm));
    for arm in arms {
        if let Some(pattern) = arm.field("pattern").filter(|pat| pat.text().contains("Err("))
            && arm.field("value").is_some_and(is_noop_rust_body)
        {
            let has_guard = pattern.field("condition").is_some();
            let is_covered = if has_guard { last_catchall_start.is_some_and(|fallback| arm.start() < fallback) } else { has_error_handler };
            if !(is_covered && is_specific_error_pattern(pattern)) {
                offsets.push(arm.start());
            }
        }
    }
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
        if place.kind() == "match_block" {
            collect_noop_match_arms(place, &mut offsets);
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
