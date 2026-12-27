use super::own_type::{OwnKind, TypeDialect, own_type_kind};
use super::rust_names::without_generics;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

const CLONE_METHODS: [&str; 3] = ["clone", "cloned", "copied"];
const AS_REF_METHODS: [&str; 4] = ["as_ref", "as_mut", "as_deref", "as_deref_mut"];
const BORROW_METHODS: [&str; 2] = ["borrow", "borrow_mut"];
const DEREF_CONVERT_METHODS: [&str; 2] = ["as_deref", "as_deref_mut"];
const UNWRAP_METHODS: [&str; 2] = ["unwrap", "expect"];
const ITER_METHODS: [&str; 6] = ["iter", "iter_mut", "into_iter", "values", "values_mut", "into_values"];
const GET_METHODS: [&str; 2] = ["get", "get_mut"];
const TUPLE_INDICES: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];
const DIRECT_WRAPPERS: [&str; 12] = ["Box", "Arc", "Rc", "RefCell", "Cell", "Mutex", "RwLock", "Weak", "Pin", "NonNull", "Cow", "ManuallyDrop"];
const OPTIONAL_WRAPPERS: [&str; 2] = ["Option", "Result"];
const MAP_COLLECTIONS: [&str; 4] = ["HashMap", "BTreeMap", "IndexMap", "DashMap"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RustOwn {
    Direct,
    Wrapped(u8),
    Optional { inner_depth: u8 },
    Collection { inner_depth: u8 },
}

impl RustOwn {
    pub fn from_depth(depth: u8) -> Self {
        if depth == 0 { Self::Direct } else { Self::Wrapped(depth) }
    }

    pub fn is_direct(self) -> bool {
        matches!(self, Self::Direct | Self::Wrapped(_))
    }

    pub fn element(self) -> Self {
        match self {
            Self::Optional { inner_depth } | Self::Collection { inner_depth } => Self::from_depth(inner_depth),
            other => other,
        }
    }
}

#[derive(Default)]
pub struct OwnTypes<'source> {
    pub fields_by_type: HashMap<&'source str, HashMap<&'source str, RustOwn>>,
    pub tuple_variant_fields: HashMap<(&'source str, &'source str), HashMap<usize, RustOwn>>,
    pub struct_variant_fields: HashMap<(&'source str, &'source str), HashMap<&'source str, RustOwn>>,
}

pub enum RustStep<'source> {
    Field(&'source str),
    Index,
    UnwrapOptional,
    Iter,
    GetOptional,
    Clone,
    AsRefConvert { is_deref: bool },
    BorrowConvert,
}

fn strip_rust_outer_refs(mut text: &str) -> &str {
    for _ in 0..8 {
        let trimmed = text.trim();
        if let Some(inner) = trimmed.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
            text = inner;
            continue;
        }
        if let Some(after_amp) = trimmed.strip_prefix('&') {
            let after_ws = after_amp.trim_start();
            let after_life = after_ws.strip_prefix('\'').map_or(after_ws, |rest| {
                let end = rest.find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').unwrap_or(rest.len());
                rest[end..].trim_start()
            });
            text = after_life.strip_prefix("mut ").unwrap_or(after_life);
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix("*const ").or_else(|| trimmed.strip_prefix("*mut ")).or_else(|| trimmed.strip_prefix("mut ")) {
            text = inner;
            continue;
        }
        return trimmed;
    }
    text.trim()
}

fn outer_type_constructor(text: &str) -> Option<(&str, &str)> {
    let trimmed = strip_rust_outer_refs(text);
    let open = trimmed.find('<')?;
    let close = trimmed.rfind('>')?;
    if close + 1 != trimmed.len() {
        return None;
    }
    let base = trimmed[..open].trim().trim_end_matches("::");
    let short = base.rsplit("::").next().unwrap_or(base);
    Some((short, trimmed[open + 1..close].trim()))
}

fn top_level_type_args(args: &str) -> Vec<&str> {
    let mut depth = 0_usize;
    let mut start = 0;
    let mut items = Vec::new();
    for (index, &byte) in args.as_bytes().iter().enumerate() {
        match byte {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let part = args[start..index].trim();
                if !part.is_empty() && !part.starts_with('\'') {
                    items.push(part);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = args[start..].trim();
    if !tail.is_empty() && !tail.starts_with('\'') {
        items.push(tail);
    }
    items
}

fn nth_type_arg(args: &str, target: usize) -> &str {
    top_level_type_args(args).get(target).copied().unwrap_or("")
}

fn direct_wrapper_depth(type_text: &str) -> u8 {
    let mut current = type_text;
    let mut depth = 0_u8;
    for _ in 0..8 {
        let Some((short, args)) = outer_type_constructor(current) else {
            break;
        };
        if !DIRECT_WRAPPERS.contains(&short) {
            break;
        }
        depth = depth.saturating_add(1);
        current = nth_type_arg(args, 0);
    }
    depth
}

fn optional_inner_depth(type_text: &str) -> u8 {
    let mut current = type_text;
    for _ in 0..8 {
        let Some((short, args)) = outer_type_constructor(current) else {
            return 0;
        };
        if OPTIONAL_WRAPPERS.contains(&short) {
            return direct_wrapper_depth(nth_type_arg(args, 0));
        }
        if DIRECT_WRAPPERS.contains(&short) {
            current = nth_type_arg(args, 0);
            continue;
        }
        return 0;
    }
    0
}

fn collection_inner_depth(type_text: &str) -> u8 {
    let mut current = type_text;
    for _ in 0..8 {
        let trimmed = strip_rust_outer_refs(current);
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            let item_type = inner.split(';').next().unwrap_or(inner).trim();
            return direct_wrapper_depth(item_type);
        }
        let Some((short, args)) = outer_type_constructor(trimmed) else {
            return 0;
        };
        if DIRECT_WRAPPERS.contains(&short) || OPTIONAL_WRAPPERS.contains(&short) {
            current = nth_type_arg(args, 0);
            continue;
        }
        let item_type = if MAP_COLLECTIONS.contains(&short) { nth_type_arg(args, 1) } else { nth_type_arg(args, 0) };
        return direct_wrapper_depth(item_type);
    }
    0
}

pub fn rust_own_type(type_text: &str, owner_name: &str) -> Option<RustOwn> {
    match own_type_kind(type_text, owner_name, TypeDialect::Rust)? {
        OwnKind::Direct => Some(RustOwn::from_depth(direct_wrapper_depth(type_text))),
        OwnKind::Optional => Some(RustOwn::Optional { inner_depth: optional_inner_depth(type_text) }),
        OwnKind::Collection => Some(RustOwn::Collection { inner_depth: collection_inner_depth(type_text) }),
    }
}

fn record_tuple_fields<'source>(ordered: Place<'source>, owner_name: &'source str, fields: &mut HashMap<&'source str, RustOwn>) {
    for (index, child) in ordered.children().filter(|node| node.is_named() && node.kind() != "visibility_modifier").enumerate() {
        if let (Some(&slot), Some(kind)) = (TUPLE_INDICES.get(index), rust_own_type(child.text(), owner_name)) {
            fields.insert(slot, kind);
        }
    }
}

fn record_struct_own_fields<'source>(place: Place<'source>, owner_name: &'source str, own_types: &mut OwnTypes<'source>) {
    let fields = own_types.fields_by_type.entry(owner_name).or_default();
    for field in place.within().filter(|node| node.kind() == "field_declaration") {
        if let (Some(kind), Some(name)) = (field.field("type").and_then(|declared| rust_own_type(declared.text(), owner_name)), field.field("name")) {
            fields.insert(name.text(), kind);
        }
    }
    if let Some(ordered) = place.field("body").filter(|body| body.kind() == "ordered_field_declaration_list") {
        record_tuple_fields(ordered, owner_name, fields);
    }
}

fn record_variant_body<'source>(body: Place<'source>, owner_name: &'source str, variant_name: &'source str, own_types: &mut OwnTypes<'source>) {
    if body.kind() == "ordered_field_declaration_list" {
        let entries = own_types.tuple_variant_fields.entry((owner_name, variant_name)).or_default();
        for (index, child) in body.children().filter(|node| node.is_named() && node.kind() != "visibility_modifier").enumerate() {
            if let Some(kind) = rust_own_type(child.text(), owner_name) {
                entries.insert(index, kind);
            }
        }
        return;
    }
    if body.kind() != "field_declaration_list" {
        return;
    }
    let entries = own_types.struct_variant_fields.entry((owner_name, variant_name)).or_default();
    for field in body.children().filter(|node| node.kind() == "field_declaration") {
        if let (Some(kind), Some(name)) = (field.field("type").and_then(|declared| rust_own_type(declared.text(), owner_name)), field.field("name")) {
            entries.insert(name.text(), kind);
        }
    }
}

fn record_enum_own_variants<'source>(place: Place<'source>, owner_name: &'source str, own_types: &mut OwnTypes<'source>) {
    for variant in place.within().filter(|node| node.kind() == "enum_variant") {
        if let (Some(name), Some(body)) = (variant.field("name").map(Place::text), variant.field("body")) {
            record_variant_body(body, owner_name, name, own_types);
        }
    }
}

pub fn collect_own_types<'source>(tree: &'source SyntaxTree<'source>) -> OwnTypes<'source> {
    let mut own_types = OwnTypes::default();
    for place in tree.places() {
        let Some(name) = place.field("name").map(Place::text) else {
            continue;
        };
        if place.kind() == "struct_item" {
            record_struct_own_fields(place, name, &mut own_types);
        }
        if place.kind() == "enum_item" {
            record_enum_own_variants(place, name, &mut own_types);
        }
    }
    own_types
}

pub fn variant_matches_owner(type_path: &str, owner_name: &str) -> bool {
    let cleaned = without_generics(type_path);
    cleaned.rsplit_once("::").is_none_or(|(prefix, _)| prefix == "Self" || prefix == owner_name)
}

pub fn rust_expr_step<'source>(place: Place<'source>) -> Option<(Option<RustStep<'source>>, Place<'source>)> {
    match place.kind() {
        "parenthesized_expression" | "reference_expression" | "unary_expression" => Some((None, place.children().find(|child| child.is_named())?)),
        "try_expression" => Some((Some(RustStep::UnwrapOptional), place.children().find(|child| child.is_named())?)),
        "index_expression" => Some((Some(RustStep::Index), place.children().find(|child| child.is_named())?)),
        "field_expression" => Some((Some(RustStep::Field(place.field("field")?.text())), place.field("value")?)),
        "call_expression" => {
            let callee = place.field("function").filter(|node| node.kind() == "field_expression")?;
            let method = callee.field("field")?.text();
            let base = callee.field("value")?;
            if CLONE_METHODS.contains(&method) {
                return Some((Some(RustStep::Clone), base));
            }
            if AS_REF_METHODS.contains(&method) {
                return Some((Some(RustStep::AsRefConvert { is_deref: DEREF_CONVERT_METHODS.contains(&method) }), base));
            }
            if BORROW_METHODS.contains(&method) {
                return Some((Some(RustStep::BorrowConvert), base));
            }
            if UNWRAP_METHODS.contains(&method) {
                return Some((Some(RustStep::UnwrapOptional), base));
            }
            if GET_METHODS.contains(&method) {
                return Some((Some(RustStep::GetOptional), base));
            }
            ITER_METHODS.contains(&method).then_some((Some(RustStep::Iter), base))
        }
        _ => None,
    }
}

pub fn match_pattern_bindings<'source>(pattern: Place<'source>, owner_name: &'source str, variant_name: &'source str, own_types: &OwnTypes<'source>) -> Vec<(Place<'source>, RustOwn)> {
    let mut bindings = Vec::new();
    if pattern.kind() == "tuple_struct_pattern"
        && let Some(slots) = own_types.tuple_variant_fields.get(&(owner_name, variant_name))
    {
        for (index, child) in pattern.children().filter(|child| child.is_named() && !child.is_field("type")).enumerate() {
            if let Some(&kind) = slots.get(&index) {
                bindings.push((child, kind));
            }
        }
        return bindings;
    }
    if pattern.kind() != "struct_pattern" {
        return bindings;
    }
    let Some(fields) = own_types.struct_variant_fields.get(&(owner_name, variant_name)) else {
        return bindings;
    };
    for field_pat in pattern.children().filter(|child| child.kind() == "field_pattern") {
        if let Some(name) = field_pat.field("name")
            && let Some(&kind) = fields.get(name.text())
        {
            bindings.push((field_pat.field("pattern").unwrap_or(name), kind));
        }
    }
    bindings
}
