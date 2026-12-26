use super::cycles::{Call, reports_of_cycles};
use super::own_type::{OwnKind, TypeDialect, own_type_kind};
use super::script_names::{DeclaredNames, Receiver, is_class_member, is_function, names_bound_by};
use crate::call_target::Target;
use crate::call_target::script::ScriptTargets;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const ITERATING_CALLS: [&str; 10] = ["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "reduce", "reduceRight"];

struct OpenFrame<'source> {
    end: usize,
    names: Vec<&'source str>,
    parameters: Vec<&'source str>,
    same_type_vars: Vec<&'source str>,
    binds_this: bool,
    is_caller: bool,
}

#[derive(Default)]
struct OpenFrames<'source> {
    frames: Vec<OpenFrame<'source>>,
    functions_by_name: HashMap<&'source str, Vec<Option<usize>>>,
    parameter_counts: HashMap<&'source str, usize>,
    same_type_vars: HashMap<&'source str, Vec<OwnKind>>,
    receivers: Vec<Option<Receiver>>,
    callers: Vec<Option<usize>>,
}

enum ScriptStep<'source> {
    Field(&'source str),
    Index,
}

fn unwrap_receiver(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "non_null_expression" | "as_expression" | "satisfies_expression");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn typed_own_parameters<'source>(frame: Place<'source>, class_name: &'source str) -> Vec<(&'source str, OwnKind)> {
    let Some(params) = frame.field("parameters") else {
        return Vec::new();
    };
    params
        .children()
        .filter(|child| child.is_named())
        .filter_map(|child| {
            let kind = child.field("type").and_then(|annotation| own_type_kind(annotation.text(), class_name, TypeDialect::Script))?;
            let pattern = child.field("pattern").filter(|pattern| pattern.kind() == "identifier")?;
            Some((pattern.text(), kind))
        })
        .collect()
}

impl<'source> OpenFrames<'source> {
    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            for name in ended.names {
                self.functions_by_name.get_mut(name).and_then(Vec::pop);
            }
            for name in ended.parameters {
                self.parameter_counts.entry(name).and_modify(|open_count| *open_count -= 1);
            }
            for name in ended.same_type_vars {
                self.same_type_vars.get_mut(name).and_then(Vec::pop);
            }
            self.receivers.truncate(self.receivers.len() - usize::from(ended.binds_this));
            self.callers.truncate(self.callers.len() - usize::from(ended.is_caller));
        }
    }

    fn bind(&mut self, name: &'source str, function: Option<usize>) {
        self.functions_by_name.entry(name).or_default().push(function);
    }

    fn mark_same_type(&mut self, name: &'source str, kind: OwnKind) {
        self.same_type_vars.entry(name).or_default().push(kind);
        if let Some(frame) = self.frames.last_mut() {
            frame.same_type_vars.push(name);
        }
    }

    fn own_var_kind(&self, name: &str) -> Option<OwnKind> {
        self.same_type_vars.get(name)?.last().copied()
    }

    fn current_receiver(&self) -> Option<Receiver> {
        self.receivers.last().copied().flatten()
    }

    fn open(&mut self, frame: Place<'source>, declared: &DeclaredNames<'source>) {
        let mut names = Vec::new();
        if let Some(own_name) = frame.field("name").filter(|_| is_function(frame) && frame.kind() != "method_definition") {
            self.bind(own_name.text(), Some(frame.id()));
            names.push(own_name.text());
        }
        for (name, function) in declared.names_in_scope(frame.id()) {
            self.bind(name, function);
            names.push(name);
        }
        let parameters = if is_function(frame) { names_bound_by(frame.field("parameters").or_else(|| frame.field("parameter"))) } else { Vec::new() };
        for name in &parameters {
            self.bind(name, None);
            names.push(name);
            *self.parameter_counts.entry(name).or_default() += 1;
        }
        let binds_this = frame.kind() != "arrow_function";
        if binds_this {
            self.receivers.push(declared.receiver_of_frame(frame.id()));
        }
        let own_params = self.current_receiver().and_then(|receiver| declared.class_name_of(receiver)).map(|class_name| typed_own_parameters(frame, class_name)).unwrap_or_default();
        let mut same_type_vars = Vec::with_capacity(own_params.len());
        for (name, kind) in own_params {
            self.same_type_vars.entry(name).or_default().push(kind);
            same_type_vars.push(name);
        }
        let caller = declared.name_of(frame.id()).map(|_| frame.id());
        let is_caller = caller.is_some() || declared.is_deferred(frame.id());
        if is_caller {
            self.callers.push(caller);
        }
        self.frames.push(OpenFrame { end: frame.range().end, names, parameters, same_type_vars, binds_this, is_caller });
    }

    fn script_expr_step(current: Place<'source>) -> Option<(Option<ScriptStep<'source>>, Place<'source>)> {
        match current.kind() {
            "subscript_expression" => Some((Some(ScriptStep::Index), unwrap_receiver(current.field("object")?))),
            "member_expression" => Some((Some(ScriptStep::Field(current.field("property")?.text())), unwrap_receiver(current.field("object")?))),
            "call_expression" => {
                let callee = current.field("function").filter(|node| node.kind() == "member_expression")?;
                let property = callee.field("property")?.text();
                let object = callee.field("object")?;
                if object.text() == "Object" && property == "values" {
                    let first_arg = current.field("arguments").and_then(|args| args.children().find(|child| child.is_named()))?;
                    return Some((None, unwrap_receiver(first_arg)));
                }
                if property == "values" {
                    return Some((None, unwrap_receiver(object)));
                }
                (property == "get").then(|| (Some(ScriptStep::Index), unwrap_receiver(object)))
            }
            _ => None,
        }
    }

    fn own_expr_kind(&self, expression: Place<'source>, declared: &DeclaredNames<'source>) -> Option<OwnKind> {
        let receiver = self.current_receiver()?;
        let mut current = unwrap_receiver(expression);
        let mut steps = Vec::new();
        for _ in 0..8 {
            let Some((step, next)) = Self::script_expr_step(current) else {
                break;
            };
            steps.extend(step);
            current = next;
        }
        let mut kind = match current.kind() {
            "this" => OwnKind::Direct,
            "identifier" => self.own_var_kind(current.text())?,
            "new_expression" if current.field("constructor").map(Place::text) == declared.class_name_of(receiver) => OwnKind::Direct,
            _ => return None,
        };
        for step in steps.into_iter().rev() {
            kind = match (kind, step) {
                (OwnKind::Direct, ScriptStep::Field(property)) => declared.own_type_field_kind(receiver, property)?,
                (OwnKind::Collection, ScriptStep::Index) => OwnKind::Direct,
                _ => return None,
            };
        }
        Some(kind)
    }

    fn record_local_own_type(&mut self, place: Place<'source>, declared: &DeclaredNames<'source>) {
        let Some(receiver) = self.current_receiver() else {
            return;
        };
        let class_name = declared.class_name_of(receiver);
        if place.kind() == "variable_declarator" {
            let Some(name) = place.field("name").filter(|node| node.kind() == "identifier") else {
                return;
            };
            let annotated = class_name.and_then(|known| place.field("type").and_then(|kind| own_type_kind(kind.text(), known, TypeDialect::Script)));
            if let Some(kind) = annotated.or_else(|| place.field("value").and_then(|value| self.own_expr_kind(value, declared))) {
                self.mark_same_type(name.text(), kind);
            }
            return;
        }
        if place.kind() == "for_in_statement" && place.field("right").and_then(|iterable| self.own_expr_kind(iterable, declared)) == Some(OwnKind::Collection) {
            for name in names_bound_by(place.field("left")) {
                self.mark_same_type(name, OwnKind::Direct);
            }
        }
    }

    fn record_callback_own_param(&mut self, call: Place<'source>, declared: &DeclaredNames<'source>) {
        let Some(callee) = call.field("function").filter(|node| node.kind() == "member_expression") else {
            return;
        };
        let property = callee.field("property").map(Place::text).unwrap_or_default();
        if !ITERATING_CALLS.contains(&property) || callee.field("object").and_then(|base| self.own_expr_kind(base, declared)) != Some(OwnKind::Collection) {
            return;
        }
        let Some(callback) = call.field("arguments").and_then(|args| args.children().find(|child| child.is_named())).filter(|node| is_function(*node)) else {
            return;
        };
        let index = usize::from(matches!(property, "reduce" | "reduceRight"));
        if let Some(name) = names_bound_by(callback.field("parameters").or_else(|| callback.field("parameter"))).get(index).copied() {
            self.mark_same_type(name, OwnKind::Direct);
        }
    }

    fn function_named(&self, name: &str) -> Option<usize> {
        self.functions_by_name.get(name)?.last().copied()?
    }

    fn receiver_named(&self, object: Place<'source>, declared: &DeclaredNames<'source>) -> Option<Receiver> {
        if self.own_expr_kind(object, declared) == Some(OwnKind::Direct) {
            return self.current_receiver();
        }
        let node = unwrap_receiver(object);
        let is_named = node.kind() == "identifier" && self.parameter_counts.get(node.text()).is_none_or(|open_count| *open_count == 0);
        is_named.then(|| declared.receiver_named(node.text())).flatten()
    }

    fn target_of(&self, callee: Place<'source>, declared: &DeclaredNames<'source>) -> Option<usize> {
        let node = unwrap_receiver(callee);
        if node.kind() == "identifier" {
            return self.function_named(node.text());
        }
        let property = node.field("property").filter(|_| node.kind() == "member_expression")?;
        declared.member_of(self.receiver_named(node.field("object")?, declared)?, property.text())
    }
}

fn called_places(call: Place<'_>) -> Vec<Place<'_>> {
    let Some(callee) = call.field("function") else {
        return Vec::new();
    };
    let is_iterating = callee.kind() == "member_expression" && callee.field("property").is_some_and(|property| ITERATING_CALLS.contains(&property.text()));
    let passed = call.field("arguments").filter(|_| is_iterating).and_then(|passed| passed.children().find(|child| child.is_named()));
    std::iter::once(callee).chain(passed).collect()
}

fn is_deferred_callback_call(call: Place<'_>) -> bool {
    let Some(callee) = call.field("function") else {
        return false;
    };
    let name = callee.field("property").unwrap_or(callee).text();
    matches!(name, "requestAnimationFrame" | "queueMicrotask" | "setImmediate" | "nextTick" | "addEventListener" | "then" | "catch" | "finally" | "on" | "once")
}

fn append_indirect_calls<'source>(tree: &'source SyntaxTree<'source>, declared: &DeclaredNames<'source>, caller_by_call: &HashMap<usize, usize>, calls: &mut Vec<Call<'source>>) {
    let mut seen: HashSet<(usize, usize)> = calls.iter().map(|entry| (entry.caller, entry.target)).collect();
    for resolved in ScriptTargets::of(tree).calls {
        if resolved.is_callback && is_deferred_callback_call(resolved.call) {
            continue;
        }
        let Some(&caller) = caller_by_call.get(&resolved.call.id()) else {
            continue;
        };
        let target = match &resolved.target {
            Target::LocalFunction { id, .. } => Some(*id),
            Target::OwnMethod { owner_id, name } => declared.member_by_owner(*owner_id, name),
            _ => None,
        };
        if let Some(target_id) = target.filter(|target_id| seen.insert((caller, *target_id)))
            && let (Some(caller_name), Some(target_name)) = (declared.name_of(caller), declared.name_of(target_id))
        {
            calls.push(Call { caller, caller_name, target: target_id, target_name });
        }
    }
}

pub fn recursion_in_scripts<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let declared = DeclaredNames::of(tree);
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
    let mut caller_by_call = HashMap::new();
    for place in tree.places() {
        open_frames.close_before(place.start());
        if place.parent().is_none() {
            for (name, function) in declared.names_in_scope(place.id()) {
                open_frames.bind(name, function);
            }
        }
        if is_function(place) || is_class_member(place) {
            open_frames.open(place, &declared);
        }
        open_frames.record_local_own_type(place, &declared);
        if place.kind() == "call_expression" {
            open_frames.record_callback_own_param(place, &declared);
        }
        let Some(caller) = open_frames.callers.last().copied().flatten().filter(|_| place.kind() == "call_expression") else {
            continue;
        };
        caller_by_call.insert(place.id(), caller);
        let targets = called_places(place).into_iter().filter_map(|called| open_frames.target_of(called, &declared));
        calls.extend(targets.filter_map(|target| Some(Call { caller, caller_name: declared.name_of(caller)?, target, target_name: declared.name_of(target)? })));
    }
    append_indirect_calls(tree, &declared, &caller_by_call, &mut calls);
    reports_of_cycles(&calls)
}
