use super::buttons::{Shape, Tag, generic_buttons, is_progress_caption, stateful_buttons_with_vars};
use super::markup_tags;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashSet;

const UNSHOWN_KINDS: [&str; 3] = ["string", "template_string", "comment"];

fn shape_of(place: Place) -> Option<Shape> {
    match place.kind() {
        "jsx_opening_element" => Some(Shape::Opening),
        "jsx_self_closing_element" => Some(Shape::SelfClosing),
        "jsx_closing_element" => Some(Shape::Closing),
        _ => None,
    }
}

fn tag_at(place: Place<'_>) -> Option<Tag<'_>> {
    let shape = shape_of(place)?;
    let name = place.field("name");
    let written = place.text();
    let name_end = name.map_or(1, |known| known.range().end - place.start());
    let attributes = written[name_end..].trim_end_matches('>').trim_end_matches('/');
    Some(Tag { range: place.range(), name: name.map_or("", Place::text), attributes, shape })
}

fn tags_by_enclosing_tag<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Vec<Tag<'tree>>> {
    let mut groups = vec![Vec::new()];
    let mut enclosing: Vec<(usize, usize)> = Vec::new();
    for tag in tree.places().filter_map(tag_at) {
        while enclosing.pop_if(|(end, _)| *end <= tag.range.start).is_some() {}
        let group = enclosing.last().map_or(0, |(_, attribute_group)| *attribute_group);
        enclosing.push((tag.range.end, groups.len()));
        groups[group].push(tag);
        groups.push(Vec::new());
    }
    groups
}

fn tags_outside_quotes<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Tag<'tree>> {
    let unshown = tree.outermost_ranges_of(&UNSHOWN_KINDS);
    let is_unshown = |offset: usize| unshown.get(unshown.partition_point(|range| range.end <= offset)).is_some_and(|range| range.start <= offset);
    markup_tags::tags_in(tree.text).into_iter().filter(|tag| !is_unshown(tag.range.start)).collect()
}

fn is_plain_fixed_string(place: Place<'_>) -> bool {
    if place.kind() == "string" {
        return !is_progress_caption(place.text());
    }
    place.kind() == "template_string" && !place.children().any(|child| child.kind() == "template_substitution") && !is_progress_caption(place.text())
}

fn plain_prop_root_and_leaf<'source>(place: Place<'source>) -> Option<(&'source str, &'source str)> {
    let mut current = place;
    let mut leaf: Option<&str> = None;
    for _ in 0..8 {
        if current.kind() == "parenthesized_expression"
            && let Some(inner) = current.children().find(|child| child.is_named())
        {
            current = inner;
            continue;
        }
        if current.kind() == "member_expression"
            && let Some(object) = current.field("object")
        {
            if leaf.is_none() {
                leaf = current.field("property").map(Place::text);
            }
            current = object;
            continue;
        }
        break;
    }
    (current.kind() == "identifier").then(|| (current.text(), leaf.unwrap_or(current.text())))
}

fn is_safe_fallback_initializer(value: Place<'_>, operator: &str, stateful: &HashSet<&str>) -> bool {
    if !value.field("right").is_some_and(is_plain_fixed_string) {
        return false;
    }
    let Some((root, leaf)) = value.field("left").and_then(plain_prop_root_and_leaf) else {
        return false;
    };
    if stateful.contains(root) {
        return false;
    }
    !(operator == "||" && (super::buttons::is_bool_state_name(root) || super::buttons::is_bool_state_name(leaf)))
}

fn is_stateful_label_initializer(value: Place<'_>, stateful: &HashSet<&str>) -> bool {
    match value.kind() {
        "ternary_expression" => true,
        "subscript_expression" => value.field("index").is_none_or(|index| !matches!(index.kind(), "number" | "string")),
        "binary_expression" => match value.operator() {
            Some("&&") => true,
            Some(op @ ("??" | "||")) => !is_safe_fallback_initializer(value, op, stateful),
            _ => false,
        },
        "template_string" => value.children().any(|child| child.kind() == "template_substitution"),
        "call_expression" => value.field("function").is_some_and(|callee| {
            let text = callee.text();
            text.ends_with(".get") || text.ends_with(".at") || matches!(text, "$derived" | "$derived.by")
        }),
        _ => false,
    }
}

fn is_svelte_reactive_statement(place: Place<'_>) -> bool {
    std::iter::successors(place.parent(), |node| node.parent()).take(6).any(|node| node.kind() == "labeled_statement" && node.field("label").is_some_and(|label| label.text() == "$"))
}

fn record_state_hook_pair<'tree>(declarator: Place<'tree>, setters: &mut std::collections::HashMap<&'tree str, &'tree str>) {
    let Some(pattern) = declarator.field("name").filter(|node| node.kind() == "array_pattern") else {
        return;
    };
    let is_state_call = declarator
        .field("value")
        .filter(|node| node.kind() == "call_expression")
        .and_then(|call| call.field("function"))
        .is_some_and(|callee| callee.text() == "useState" || callee.text().ends_with(".useState"));
    if !is_state_call {
        return;
    }
    let names: Vec<&str> = pattern.children().filter(|child| child.kind() == "identifier").map(Place::text).collect();
    if names.len() >= 2 {
        setters.insert(names[1], names[0]);
    }
}

fn record_called_setters<'tree>(tree: &'tree SyntaxTree<'tree>, setters: &std::collections::HashMap<&'tree str, &'tree str>, stateful: &mut HashSet<&'tree str>) {
    if setters.is_empty() {
        return;
    }
    for place in tree.places().filter(|node| node.kind() == "call_expression") {
        let getter = place.field("function").filter(|node| node.kind() == "identifier").and_then(|callee| setters.get(callee.text())).copied();
        stateful.extend(getter);
    }
}

pub struct LabelBindings<'tree> {
    pub declared: HashSet<&'tree str>,
    pub stateful: HashSet<&'tree str>,
}

fn record_stateful_declarators<'tree>(declarators: &[(&'tree str, Place<'tree>)], stateful: &mut HashSet<&'tree str>) {
    for _ in 0..2 {
        for &(name, value) in declarators {
            if is_stateful_label_initializer(value, stateful) {
                stateful.insert(name);
            }
        }
    }
}

pub fn label_bindings_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> LabelBindings<'tree> {
    let mut stateful = HashSet::new();
    let mut declared = HashSet::new();
    let mut state_setters = std::collections::HashMap::new();
    let mut declarators = Vec::new();
    for place in tree.places() {
        if place.kind() == "variable_declarator" {
            record_state_hook_pair(place, &mut state_setters);
            let Some(name) = place.field("name").filter(|node| node.kind() == "identifier") else {
                continue;
            };
            declared.insert(name.text());
            if let Some(value) = place.field("value") {
                declarators.push((name.text(), value));
            }
            continue;
        }
        if matches!(place.kind(), "assignment_expression" | "augmented_assignment_expression")
            && let Some(left) = place.field("left").filter(|node| node.kind() == "identifier")
            && (declared.contains(left.text()) || is_svelte_reactive_statement(place))
        {
            stateful.insert(left.text());
        }
    }
    record_called_setters(tree, &state_setters, &mut stateful);
    record_stateful_declarators(&declarators, &mut stateful);
    LabelBindings { declared, stateful }
}

fn is_jsx_render_callback(function: Place<'_>) -> bool {
    let Some(parent) = function.parent() else {
        return false;
    };
    if parent.kind() == "jsx_expression" {
        return true;
    }
    parent.kind() == "arguments"
        && parent
            .parent()
            .filter(|call| call.kind() == "call_expression")
            .and_then(|call| call.field("function"))
            .filter(|callee| callee.kind() == "member_expression")
            .and_then(|callee| callee.field("property"))
            .is_some_and(|prop| matches!(prop.text(), "map" | "flatMap"))
}

fn collect_param_identifiers<'tree>(function: Place<'tree>, target: &mut HashSet<&'tree str>) {
    if let Some(single) = function.field("parameter").filter(|node| node.kind() == "identifier") {
        target.insert(single.text());
    }
    let Some(params) = function.field("parameters") else {
        return;
    };
    for param in params.children().filter(|child| child.is_named()) {
        let pattern = param.field("pattern").unwrap_or(param);
        if pattern.kind() == "identifier" {
            target.insert(pattern.text());
        }
    }
}

fn jsx_render_params<'tree>(tree: &'tree SyntaxTree<'tree>) -> HashSet<&'tree str> {
    let mut params = HashSet::new();
    for place in tree.places() {
        if matches!(place.kind(), "arrow_function" | "function_expression") && is_jsx_render_callback(place) {
            collect_param_identifiers(place, &mut params);
        }
    }
    params
}

fn collect_buttons<'tree>(tree: &'tree SyntaxTree<'tree>, select: impl Fn(&'tree str, Vec<Tag<'tree>>) -> Vec<usize>) -> Vec<usize> {
    if tree.is_broken() {
        return select(tree.text, tags_outside_quotes(tree));
    }
    let mut offsets: Vec<usize> = tags_by_enclosing_tag(tree).into_iter().flat_map(|tags| select(tree.text, tags)).collect();
    offsets.sort_unstable();
    offsets
}

pub fn stateful_buttons_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let stateful_vars = label_bindings_in(tree).stateful;
    let render_params = jsx_render_params(tree);
    collect_buttons(tree, |text, tags| stateful_buttons_with_vars(text, tags, &stateful_vars, &render_params))
}

pub fn generic_buttons_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    collect_buttons(tree, generic_buttons)
}
