use super::own_type::{OwnKind, TypeDialect, own_type_kind};
use super::rust_names::without_generics;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

const PRESERVE_METHODS: [&str; 9] = ["as_ref", "as_mut", "as_deref", "as_deref_mut", "borrow", "borrow_mut", "clone", "cloned", "copied"];
const UNWRAP_METHODS: [&str; 2] = ["unwrap", "expect"];
const ITER_METHODS: [&str; 6] = ["iter", "iter_mut", "into_iter", "values", "values_mut", "into_values"];
const GET_METHODS: [&str; 2] = ["get", "get_mut"];
const TUPLE_INDICES: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];

#[derive(Default)]
pub struct OwnTypes<'source> {
    pub fields_by_type: HashMap<&'source str, HashMap<&'source str, OwnKind>>,
    pub tuple_variant_fields: HashMap<(&'source str, &'source str), HashMap<usize, OwnKind>>,
    pub struct_variant_fields: HashMap<(&'source str, &'source str), HashMap<&'source str, OwnKind>>,
}

pub enum RustStep<'source> {
    Field(&'source str),
    Index,
    UnwrapOptional,
    Iter,
    GetOptional,
}

pub fn rust_own_type(type_text: &str, owner_name: &str) -> Option<OwnKind> {
    own_type_kind(type_text, owner_name, TypeDialect::Rust)
}

fn record_tuple_fields<'source>(ordered: Place<'source>, owner_name: &'source str, fields: &mut HashMap<&'source str, OwnKind>) {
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
            if PRESERVE_METHODS.contains(&method) {
                return Some((None, base));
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

pub fn match_pattern_bindings<'source>(pattern: Place<'source>, owner_name: &'source str, variant_name: &'source str, own_types: &OwnTypes<'source>) -> Vec<(Place<'source>, OwnKind)> {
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
