use super::own_type::{OwnKind, TypeDialect, own_type_kind};
use super::reaches::Reaches;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::first_word_of;
use std::collections::HashMap;
use std::ops::Range;

const DECLARATIONS: [&str; 8] =
    ["short_var_declaration", "var_spec", "const_spec", "range_clause", "receive_statement", "type_switch_statement", "parameter_declaration", "variadic_parameter_declaration"];
const SCOPES: [&str; 10] =
    ["block", "for_statement", "if_statement", "expression_switch_statement", "type_switch_statement", "expression_case", "type_case", "default_case", "communication_case", "func_literal"];

#[derive(Clone, Copy)]
pub struct Receiver<'source> {
    pub name: Option<&'source str>,
    pub type_name: &'source str,
}

#[derive(Default)]
pub struct DeclaredNames<'source> {
    name_by_function: HashMap<usize, &'source str>,
    functions: HashMap<(&'source str, &'source str), usize>,
    declared_at: HashMap<&'source str, Vec<usize>>,
    own_type_fields: HashMap<&'source str, HashMap<&'source str, OwnKind>>,
    replacements: Reaches<'source>,
}

pub fn receiver_of(function: Place<'_>) -> Receiver<'_> {
    let declared = function.field("receiver").and_then(|receiver| receiver.children().find(|child| child.kind() == "parameter_declaration"));
    let type_text = declared.and_then(|known| known.field("type")).map_or("", Place::text);
    Receiver {
        name: declared.and_then(|known| known.field("name")).map(Place::text),
        type_name: first_word_of(type_text.trim_start_matches(|letter: char| !letter.is_alphanumeric() && letter != '_')),
    }
}

fn named_children(list: Place<'_>) -> impl Iterator<Item = Place<'_>> {
    list.children().filter(|child| child.is_named())
}

fn assigned_name(literal: Place<'_>) -> Option<&str> {
    let values = literal.parent().filter(|values| values.kind() == "expression_list")?;
    let assignment = values.parent().filter(|assignment| assignment.kind() == "assignment_statement")?;
    let position = named_children(values).position(|value| value == literal)?;
    let target = named_children(assignment.field("left")?).nth(position)?;
    (target.kind() == "identifier").then_some(target.text())
}

fn names_declared_by(declaration: Place<'_>) -> impl Iterator<Item = &str> {
    let named = declaration.field("left").or_else(|| declaration.field("alias")).unwrap_or(declaration);
    named.children().filter(|child| child.kind() == "identifier").map(Place::text)
}

impl<'source> DeclaredNames<'source> {
    pub fn of(tree: &'source SyntaxTree<'source>) -> Self {
        let mut declared = Self::default();
        let mut open_scope_ends: Vec<usize> = Vec::new();
        for place in tree.places() {
            while open_scope_ends.pop_if(|end| *end <= place.start()).is_some() {}
            if SCOPES.contains(&place.kind()) {
                open_scope_ends.push(place.range().end);
            }
            if DECLARATIONS.contains(&place.kind()) {
                declared.record_locals(place, open_scope_ends.last().copied());
            }
            if place.kind() == "type_spec" {
                declared.record_struct_fields(place);
            }
            declared.record_function(place);
        }
        declared.replacements.settle();
        declared
    }

    fn record_locals(&mut self, declaration: Place<'source>, scope_end: Option<usize>) {
        for name in names_declared_by(declaration) {
            self.declared_at.entry(name).or_default().push(declaration.start());
            if let Some(end) = scope_end {
                self.replacements.add(0, name, declaration.start()..end);
            }
        }
    }

    fn record_function(&mut self, place: Place<'source>) {
        match place.kind() {
            "function_declaration" | "method_declaration" => {
                let Some(name) = place.field("name").map(Place::text) else {
                    return;
                };
                self.functions.insert((receiver_of(place).type_name, name), place.id());
                self.name_by_function.insert(place.id(), name);
            }
            "func_literal" => self.name_by_function.extend(assigned_name(place).map(|name| (place.id(), name))),
            _ => {}
        }
    }

    pub fn name_of(&self, function: usize) -> Option<&'source str> {
        self.name_by_function.get(&function).copied()
    }

    pub fn function_on(&self, type_name: &str, name: &str) -> Option<usize> {
        self.functions.get(&(type_name, name)).copied()
    }

    pub fn is_declared_in(&self, name: &str, range: &Range<usize>) -> bool {
        let Some(offsets) = self.declared_at.get(name) else {
            return false;
        };
        offsets.get(offsets.partition_point(|offset| *offset < range.start)).is_some_and(|offset| *offset < range.end)
    }

    fn record_struct_fields(&mut self, type_spec: Place<'source>) {
        let (Some(name), Some(kind)) = (type_spec.field("name"), type_spec.field("type")) else {
            return;
        };
        if kind.kind() != "struct_type" {
            return;
        }
        let type_name = name.text();
        let fields = self.own_type_fields.entry(type_name).or_default();
        for field in kind.within().filter(|node| node.kind() == "field_declaration") {
            let Some(own_kind) = field.field("type").and_then(|declared_type| own_type_kind(declared_type.text(), type_name, TypeDialect::Go)) else {
                continue;
            };
            for field_name in field.children().filter(|child| child.kind() == "field_identifier").map(Place::text) {
                fields.insert(field_name, own_kind);
            }
        }
    }

    pub fn own_type_field_kind(&self, type_name: &str, field_name: &str) -> Option<OwnKind> {
        self.own_type_fields.get(type_name)?.get(field_name).copied()
    }

    pub fn is_replaced_at(&self, name: &str, offset: usize) -> bool {
        self.replacements.cover(0, name, offset)
    }
}
