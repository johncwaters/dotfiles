use super::cycles::{Call, reports_of_cycles};
use super::go_names::{DeclaredNames, Receiver, receiver_of};
use super::own_type::{OwnKind, TypeDialect, own_type_kind};
use crate::pattern::Pattern;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::{floor_boundary, is_word_byte};
use std::collections::{HashMap, HashSet};

const MAX_NAME_BYTES: usize = 200;

static ITERATING_CALL: Pattern =
    Pattern::new(r"(?:^|\W)(?:(?:Each|Filter|ForEach|Inspect|Iterate|Map|Range|Visit|Walk)(?:[A-Z]\w*)?|(?:Contains|Delete|Index|Sort|SortStable)Func|Do|Slice|SliceStable)$");

struct OpenFrame<'source> {
    end: usize,
    literal_name: Option<&'source str>,
    aliases: Vec<&'source str>,
    same_type_vars: Vec<&'source str>,
}

#[derive(Default)]
struct OpenFrames<'source> {
    function: Option<Place<'source>>,
    frames: Vec<OpenFrame<'source>>,
    callers: Vec<Option<usize>>,
    literals_by_name: HashMap<&'source str, Vec<Place<'source>>>,
    aliases_by_name: HashMap<&'source str, Vec<usize>>,
    same_type_vars: HashMap<&'source str, Vec<OwnKind>>,
}

enum GoStep<'source> {
    Field(&'source str),
    Index,
}

fn is_iterating(callee: Place) -> bool {
    let text = callee.text();
    let start = floor_boundary(text, text.len().saturating_sub(MAX_NAME_BYTES));
    text.bytes().last().is_some_and(is_word_byte) && ITERATING_CALL.matches(&text[start..])
}

fn runs_later(frame: Place) -> bool {
    let Some(parent) = frame.parent().filter(|_| frame.kind() == "func_literal") else {
        return frame.kind() == "go_statement";
    };
    let receiving_call = parent.parent().filter(|_| parent.kind() == "argument_list");
    parent.kind() != "call_expression" && !receiving_call.and_then(|call| call.field("function")).is_some_and(is_iterating)
}

fn callee_of(call: Place<'_>) -> Option<Place<'_>> {
    let callee = call.field(if call.kind() == "call_expression" { "function" } else { "type" })?;
    if matches!(callee.kind(), "generic_type" | "index_expression" | "index_list_expression") { callee.first_child() } else { Some(callee) }
}

fn unwrap_go_expr(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "unary_expression");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn record_go_called_param(call: Place<'_>, open_functions: &[(usize, usize, Vec<&str>)], callable: &mut HashMap<usize, Vec<usize>>) {
    let Some(callee) = callee_of(call).filter(|node| node.kind() == "identifier") else {
        return;
    };
    let Some((function_id, _, params)) = open_functions.iter().rev().find(|(_, _, names)| names.contains(&callee.text())) else {
        return;
    };
    if let Some(position) = params.iter().position(|name| *name == callee.text()) {
        let slots = callable.entry(*function_id).or_default();
        if !slots.contains(&position) {
            slots.push(position);
        }
    }
}

fn collect_go_callable_params(tree: &SyntaxTree) -> HashMap<usize, Vec<usize>> {
    let mut callable: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut open_functions: Vec<(usize, usize, Vec<&str>)> = Vec::new();
    for place in tree.places() {
        while open_functions.pop_if(|(_, end, _)| *end <= place.start()).is_some() {}
        if matches!(place.kind(), "function_declaration" | "method_declaration") {
            let params: Vec<&str> = place
                .field("parameters")
                .into_iter()
                .flat_map(Place::children)
                .filter(|child| child.kind() == "parameter_declaration")
                .flat_map(|param| param.children().filter(|child| child.kind() == "identifier").map(Place::text))
                .collect();
            open_functions.push((place.id(), place.range().end, params));
        }
        if place.kind() == "call_expression" {
            record_go_called_param(place, &open_functions, &mut callable);
        }
    }
    callable
}

fn own_method_parameters<'source>(place: Place<'source>) -> Vec<(&'source str, OwnKind)> {
    if place.kind() != "method_declaration" {
        return Vec::new();
    }
    let receiver = receiver_of(place);
    let mut bound = Vec::new();
    for param in place.field("parameters").into_iter().flat_map(Place::children).filter(|child| matches!(child.kind(), "parameter_declaration" | "variadic_parameter_declaration")) {
        let raw_type = param.field("type").map(Place::text).unwrap_or_default();
        let own_kind = if param.kind() == "variadic_parameter_declaration" {
            own_type_kind(raw_type, receiver.type_name, TypeDialect::Go).map(|_| OwnKind::Collection)
        } else {
            own_type_kind(raw_type, receiver.type_name, TypeDialect::Go)
        };
        if let Some(kind) = own_kind {
            bound.extend(param.children().filter(|child| child.kind() == "identifier").map(|id| (id.text(), kind)));
        }
    }
    bound
}

impl<'source> OpenFrames<'source> {
    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            self.callers.pop();
            if let Some(literals) = ended.literal_name.and_then(|name| self.literals_by_name.get_mut(name)) {
                literals.pop();
            }
            for name in ended.aliases {
                self.aliases_by_name.get_mut(name).and_then(Vec::pop);
            }
            for name in ended.same_type_vars {
                self.same_type_vars.get_mut(name).and_then(Vec::pop);
            }
        }
    }

    fn mark_same_type(&mut self, name: &'source str, kind: OwnKind) {
        self.same_type_vars.entry(name).or_default().push(kind);
        if let Some(frame) = self.frames.last_mut() {
            frame.same_type_vars.push(name);
        }
    }

    fn bind_alias(&mut self, name: &'source str, target: usize) {
        self.aliases_by_name.entry(name).or_default().push(target);
        if let Some(frame) = self.frames.last_mut() {
            frame.aliases.push(name);
        }
    }

    fn current_receiver(&self) -> Option<Receiver<'source>> {
        self.function.map(receiver_of).filter(|receiver| !receiver.type_name.is_empty())
    }

    fn open(&mut self, place: Place<'source>, declared: &DeclaredNames<'source>) {
        let is_function = matches!(place.kind(), "function_declaration" | "method_declaration");
        let name = declared.name_of(place.id());
        if name.is_none() && !runs_later(place) {
            return;
        }
        if is_function {
            self.function = Some(place);
        }
        let literal_name = name.filter(|_| !is_function);
        if let Some(known) = literal_name {
            self.literals_by_name.entry(known).or_default().push(place);
        }
        let own_params = own_method_parameters(place);
        let mut same_type_vars = Vec::with_capacity(own_params.len());
        for (param_name, kind) in own_params {
            self.same_type_vars.entry(param_name).or_default().push(kind);
            same_type_vars.push(param_name);
        }
        self.callers.push(name.map(|_| place.id()));
        self.frames.push(OpenFrame { end: place.range().end, literal_name, aliases: Vec::new(), same_type_vars });
    }

    fn own_receiver_kind(&self, expr: Place<'source>, declared: &DeclaredNames<'source>) -> Option<OwnKind> {
        let receiver = self.current_receiver()?;
        let mut current = unwrap_go_expr(expr);
        let mut steps = Vec::new();
        for _ in 0..8 {
            match current.kind() {
                "index_expression" => {
                    steps.push(GoStep::Index);
                    current = unwrap_go_expr(current.field("operand")?);
                }
                "selector_expression" => {
                    steps.push(GoStep::Field(current.field("field")?.text()));
                    current = unwrap_go_expr(current.field("operand")?);
                }
                _ => break,
            }
        }
        let mut kind = match current.kind() {
            "identifier" if Some(current.text()) == receiver.name && !declared.is_replaced_at(current.text(), current.start()) => OwnKind::Direct,
            "identifier" => self.same_type_vars.get(current.text())?.last().copied()?,
            _ => return None,
        };
        for step in steps.into_iter().rev() {
            kind = match (kind, step) {
                (OwnKind::Direct, GoStep::Field(field)) => declared.own_type_field_kind(receiver.type_name, field)?,
                (OwnKind::Collection, GoStep::Index) => OwnKind::Direct,
                _ => return None,
            };
        }
        Some(kind)
    }

    fn record_range_own(&mut self, place: Place<'source>, declared: &DeclaredNames<'source>) {
        if place.field("right").and_then(|iterable| self.own_receiver_kind(iterable, declared)) != Some(OwnKind::Collection) {
            return;
        }
        let ids: Vec<&str> = place.field("left").into_iter().flat_map(Place::children).filter(|child| child.kind() == "identifier").map(Place::text).collect();
        if let Some(&value_name) = ids.get(1).filter(|&&name| name != "_") {
            self.mark_same_type(value_name, OwnKind::Direct);
        }
    }

    fn record_binding(&mut self, place: Place<'source>, declared: &DeclaredNames<'source>) {
        if place.kind() == "range_clause" {
            self.record_range_own(place, declared);
            return;
        }
        if !matches!(place.kind(), "short_var_declaration" | "var_spec") {
            return;
        }
        let Some(left) = place.field("left").or_else(|| place.field("name")) else {
            return;
        };
        let lhs = left.children().find(|child| child.kind() == "identifier").unwrap_or(left);
        if lhs.kind() != "identifier" {
            return;
        }
        let annotated = self.current_receiver().and_then(|receiver| place.field("type").and_then(|kind| own_type_kind(kind.text(), receiver.type_name, TypeDialect::Go)));
        let rhs = place.field("right").or_else(|| place.field("value")).map(|right| right.children().find(|child| child.is_named()).unwrap_or(right));
        if let Some(kind) = annotated.or_else(|| rhs.and_then(|expr| self.own_receiver_kind(expr, declared))) {
            self.mark_same_type(lhs.text(), kind);
        }
        if let Some(target) = rhs.filter(|node| node.kind() == "identifier").and_then(|node| self.target_named(node.text(), self.function?, declared)) {
            self.bind_alias(lhs.text(), target);
        }
    }

    fn target_named(&self, name: &str, function: Place, declared: &DeclaredNames) -> Option<usize> {
        if let Some(&aliased) = self.aliases_by_name.get(name).and_then(|stack| stack.last()) {
            return Some(aliased);
        }
        let literal = self.literals_by_name.get(name).and_then(|literals| literals.last());
        let scope = literal.copied().unwrap_or(function);
        if declared.is_declared_in(name, &scope.range()) {
            return None;
        }
        literal.map_or_else(|| declared.function_on("", name), |known| Some(known.id()))
    }

    fn callback_targets(&self, call: Place<'source>, function: Place<'source>, declared: &DeclaredNames<'source>, slots: &[usize]) -> Vec<usize> {
        let arguments: Vec<Place> = call.field("arguments").into_iter().flat_map(Place::children).filter(|child| child.is_named()).collect();
        slots.iter().filter_map(|&slot| arguments.get(slot).filter(|node| node.kind() == "identifier")).filter_map(|argument| self.target_named(argument.text(), function, declared)).collect()
    }

    fn targets_of(&self, call: Place<'source>, declared: &DeclaredNames<'source>, callable_params: &HashMap<usize, Vec<usize>>) -> Vec<usize> {
        let (Some(callee), Some(function)) = (callee_of(call), self.function) else {
            return Vec::new();
        };
        let direct = match callee.kind() {
            "identifier" | "type_identifier" => self.target_named(callee.text(), function, declared),
            "selector_expression" => self
                .current_receiver()
                .filter(|_| callee.field("operand").and_then(|operand| self.own_receiver_kind(operand, declared)) == Some(OwnKind::Direct))
                .and_then(|receiver| declared.function_on(receiver.type_name, callee.field("field")?.text())),
            _ => None,
        };
        let mut results: Vec<usize> = direct.into_iter().collect();
        if let Some(slots) = direct.and_then(|target| callable_params.get(&target)) {
            results.extend(self.callback_targets(call, function, declared, slots));
        }
        results
    }
}

pub fn recursion_in_go<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let declared = DeclaredNames::of(tree);
    let callable_params = collect_go_callable_params(tree);
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
    for place in tree.places() {
        open_frames.close_before(place.start());
        open_frames.open(place, &declared);
        open_frames.record_binding(place, &declared);
        let Some(caller) = open_frames.callers.last().copied().flatten().filter(|_| matches!(place.kind(), "call_expression" | "type_conversion_expression")) else {
            continue;
        };
        let targets = open_frames.targets_of(place, &declared, &callable_params);
        let mut seen = HashSet::new();
        calls.extend(
            targets
                .into_iter()
                .filter(|target| seen.insert(*target))
                .filter_map(|known| Some(Call { caller, caller_name: declared.name_of(caller)?, target: known, target_name: declared.name_of(known)? })),
        );
    }
    reports_of_cycles(&calls)
}
