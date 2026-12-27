use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

pub(super) const EXTRA_NODES: [&str; 2] = ["comment", "line_continuation"];
pub(super) const UNPACK_TARGETS: [&str; 3] = ["pattern_list", "tuple_pattern", "list_pattern"];
const CONSTRUCTOR: &str = "__init__";
const KNOWN_OVERRIDE_METHODS: [&str; 37] = [
    "to_internal_value",
    "to_representation",
    "validate",
    "create",
    "update",
    "perform_create",
    "perform_update",
    "perform_destroy",
    "get",
    "post",
    "put",
    "patch",
    "delete",
    "head",
    "options",
    "list",
    "retrieve",
    "handle",
    "render",
    "clean",
    "save",
    "form_valid",
    "form_invalid",
    "dispatch",
    "get_queryset",
    "get_object",
    "get_context_data",
    "has_permission",
    "has_object_permission",
    "authenticate",
    "process_request",
    "process_response",
    "process_exception",
    "get_prep_value",
    "from_db_value",
    "to_python",
    "value_from_datadict",
];

pub(super) struct PythonTreeContext {
    pub(super) typed_dict_starts: HashSet<usize>,
    pub(super) derived_class_starts: HashSet<usize>,
    pub(super) exempt_parameter_lists: HashSet<usize>,
    pub(super) coordinate_containers: HashSet<usize>,
}

fn has_real_superclass(class_node: Place) -> bool {
    let Some(superclasses) = class_node.field("superclasses") else {
        return false;
    };
    superclasses
        .children()
        .filter(|child| child.is_named() && !EXTRA_NODES.contains(&child.kind()) && !matches!(child.kind(), "keyword_argument" | "dictionary_splat"))
        .any(|base| !matches!(base.unwrap_kinds_ignoring(&["parenthesized_expression"], &EXTRA_NODES).text().trim(), "object" | "builtins.object"))
}

fn base_type_name(base: Place<'_>) -> &str {
    let target = if base.kind() == "subscript" { base.field("value").unwrap_or(base) } else { base };
    target.text().trim()
}

fn class_inherits_typed_dict(class_node: Place<'_>, typed_dicts: &HashSet<&str>) -> bool {
    let Some(supers) = class_node.field("superclasses") else {
        return false;
    };
    supers.children().filter(|child| child.is_named() && child.kind() != "keyword_argument").any(|base| {
        let name = base_type_name(base);
        name == "TypedDict" || name.ends_with(".TypedDict") || typed_dicts.contains(name)
    })
}

fn matches_decorator_name(decorator: Place<'_>, decorator_name: &str) -> bool {
    let Some(expression) = decorator.children().find(|child| child.is_named() && !EXTRA_NODES.contains(&child.kind())) else {
        return false;
    };
    let text = expression.unwrap_kinds_ignoring(&["parenthesized_expression"], &EXTRA_NODES).text().trim();
    text == decorator_name || text.strip_suffix(decorator_name).is_some_and(|prefix| prefix.ends_with('.'))
}

fn is_dunder_method(method_name: &str) -> bool {
    method_name.len() > 4 && method_name.starts_with("__") && method_name.ends_with("__")
}

fn is_exempt_override_method(method: Place<'_>, derived_class_starts: &HashSet<usize>) -> bool {
    let Some(method_name) = method.field("name").map(Place::text) else {
        return false;
    };
    let undecorated = method.parent().filter(|parent| parent.kind() == "decorated_definition").unwrap_or(method);
    let is_derived = undecorated.parent().and_then(Place::parent).filter(|owner| owner.kind() == "class_definition").is_some_and(|owner| derived_class_starts.contains(&owner.start()));
    if method_name == CONSTRUCTOR || !is_derived {
        return false;
    }
    let mut is_static = false;
    let mut has_override = false;
    if let Some(decorated) = method.parent().filter(|parent| parent.kind() == "decorated_definition") {
        for decorator in decorated.children().filter(|child| child.kind() == "decorator") {
            is_static |= matches_decorator_name(decorator, "staticmethod");
            has_override |= matches_decorator_name(decorator, "override");
        }
    }
    !is_static && (has_override || is_dunder_method(method_name) || KNOWN_OVERRIDE_METHODS.contains(&method_name))
}

fn class_pattern_container_of(name: Place<'_>) -> Option<usize> {
    let mut current = name;
    for _ in 0..5 {
        let parent = current.parent()?;
        if parent.kind() == "class_pattern" {
            return (parent.children().find(|child| child.is_named()) != Some(current)).then_some(parent.id());
        }
        if parent.kind() == "keyword_pattern" && parent.children().filter(|child| child.is_named()).nth(1) != Some(current) {
            return None;
        }
        if !matches!(parent.kind(), "dotted_name" | "case_pattern" | "as_pattern" | "keyword_pattern") {
            return None;
        }
        current = parent;
    }
    None
}

pub(super) fn coordinate_container_of(name: Place<'_>) -> Option<usize> {
    let holder = name.parent()?;
    match holder.kind() {
        "parameters" | "lambda_parameters" => Some(holder.id()),
        "typed_parameter" if !name.is_field("type") => holder.parent().map(Place::id),
        "typed_default_parameter" | "default_parameter" if name.is_field("name") => holder.parent().map(Place::id),
        "assignment" if name.is_field("left") => holder.parent().filter(|node| node.kind() == "expression_statement").and_then(Place::parent).map(Place::id),
        "attribute" if name.is_field("attribute") && holder.field("object").is_some_and(|receiver| receiver.text() == "self") => {
            holder.parent().filter(|node| node.kind() == "assignment" && holder.is_field("left")).and_then(Place::parent).and_then(Place::parent).map(Place::id)
        }
        kind if UNPACK_TARGETS.contains(&kind) => Some(holder.id()),
        _ => class_pattern_container_of(name),
    }
}

pub(super) fn collect_python_tree_context(tree: &SyntaxTree<'_>) -> PythonTreeContext {
    let mut typed_dict_names = HashSet::new();
    let mut typed_dict_starts = HashSet::new();
    let mut derived_class_starts = HashSet::new();
    let mut exempt_parameter_lists = HashSet::new();
    let mut coordinate_masks: HashMap<usize, u8> = HashMap::new();
    for place in tree.places() {
        if place.kind() == "class_definition" {
            if has_real_superclass(place) {
                derived_class_starts.insert(place.start());
            }
            if class_inherits_typed_dict(place, &typed_dict_names) {
                typed_dict_starts.insert(place.start());
                typed_dict_names.extend(place.field("name").map(Place::text));
            }
            continue;
        }
        if place.kind() == "function_definition" && is_exempt_override_method(place, &derived_class_starts) {
            exempt_parameter_lists.extend(place.field("parameters").map(Place::start));
            continue;
        }
        if place.kind() == "identifier"
            && let Some(bit) = match place.text() {
                "x" => Some(1),
                "y" => Some(2),
                _ => None,
            }
            && let Some(container) = coordinate_container_of(place)
        {
            *coordinate_masks.entry(container).or_default() |= bit;
        }
    }
    let coordinate_containers = coordinate_masks.into_iter().filter(|(_, mask)| *mask == 3).map(|(container, _)| container).collect();
    PythonTreeContext { typed_dict_starts, derived_class_starts, exempt_parameter_lists, coordinate_containers }
}

pub(super) fn is_in_a_derived_class(member: Place, context: &PythonTreeContext) -> bool {
    let undecorated = member.parent().filter(|parent| parent.kind() == "decorated_definition").unwrap_or(member);
    let class = undecorated.parent().and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.is_some_and(|owner| context.derived_class_starts.contains(&owner.start()))
}

pub(super) fn is_in_a_typed_dict(assignment: Place<'_>, context: &PythonTreeContext) -> bool {
    let class = assignment.parent().filter(|parent| parent.kind() == "expression_statement").and_then(Place::parent).and_then(Place::parent).filter(|owner| owner.kind() == "class_definition");
    class.is_some_and(|owner| context.typed_dict_starts.contains(&owner.start()))
}

pub(super) fn is_derived_override_parameters(param_list: Place, context: &PythonTreeContext) -> bool {
    param_list.kind() == "parameters" && context.exempt_parameter_lists.contains(&param_list.start())
}
