use super::cycles::{Call, reports_of_cycles};
use super::script_names::{DeclaredNames, Receiver, is_class_member, is_function, mentions_type_name, names_bound_by};
use crate::call_target::Target;
use crate::call_target::script::ScriptTargets;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const ITERATING_CALLS: [&str; 10] = ["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "reduce", "reduceRight"];
const TREE_LINK_NAMES: [&str; 15] = ["left", "right", "next", "prev", "previous", "parent", "child", "children", "neighbor", "neighbors", "neighbour", "neighbours", "sibling", "siblings", "subnodes"];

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
    same_type_counts: HashMap<&'source str, usize>,
    receivers: Vec<Option<Receiver>>,
    callers: Vec<Option<usize>>,
}

fn unwrap_receiver(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let next = match current.kind() {
            "parenthesized_expression" | "non_null_expression" | "as_expression" | "satisfies_expression" => current.children().find(|child| child.is_named()),
            "subscript_expression" => current.field("object"),
            _ => None,
        };
        let Some(inner) = next else {
            break;
        };
        current = inner;
    }
    current
}

fn typed_own_parameters<'source>(frame: Place<'source>, class_name: &'source str) -> Vec<&'source str> {
    let Some(params) = frame.field("parameters") else {
        return Vec::new();
    };
    params
        .children()
        .filter(|child| child.is_named())
        .filter(|child| child.field("type").is_some_and(|kind| mentions_type_name(kind.text(), class_name)))
        .filter_map(|child| child.field("pattern").filter(|pattern| pattern.kind() == "identifier").map(Place::text))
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
                self.same_type_counts.entry(name).and_modify(|open_count| *open_count -= 1);
            }
            self.receivers.truncate(self.receivers.len() - usize::from(ended.binds_this));
            self.callers.truncate(self.callers.len() - usize::from(ended.is_caller));
        }
    }

    fn bind(&mut self, name: &'source str, function: Option<usize>) {
        self.functions_by_name.entry(name).or_default().push(function);
    }

    fn mark_same_type(&mut self, name: &'source str) {
        *self.same_type_counts.entry(name).or_default() += 1;
        if let Some(frame) = self.frames.last_mut() {
            frame.same_type_vars.push(name);
        }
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
        let same_type_vars = self.current_receiver().and_then(|receiver| declared.class_name_of(receiver)).map(|class_name| typed_own_parameters(frame, class_name)).unwrap_or_default();
        for name in &same_type_vars {
            *self.same_type_counts.entry(name).or_default() += 1;
        }
        let caller = declared.name_of(frame.id()).map(|_| frame.id());
        let is_caller = caller.is_some() || declared.is_deferred(frame.id());
        if is_caller {
            self.callers.push(caller);
        }
        self.frames.push(OpenFrame { end: frame.range().end, names, parameters, same_type_vars, binds_this, is_caller });
    }

    fn own_field_base<'a>(&self, member: Place<'a>, receiver: Receiver, declared: &DeclaredNames<'source>) -> Option<Place<'a>> {
        let property = member.field("property")?.text();
        (declared.is_own_type_field(receiver, property) || TREE_LINK_NAMES.contains(&property)).then(|| member.field("object")).flatten()
    }

    fn is_own_type_expression(&self, expression: Place<'source>, declared: &DeclaredNames<'source>) -> bool {
        let Some(receiver) = self.current_receiver() else {
            return false;
        };
        let mut current = unwrap_receiver(expression);
        for _ in 0..8 {
            if current.kind() == "this" {
                return true;
            }
            if current.kind() == "identifier" {
                return self.same_type_counts.get(current.text()).is_some_and(|count| *count > 0);
            }
            let Some(base) = (current.kind() == "member_expression").then(|| self.own_field_base(current, receiver, declared)).flatten() else {
                return false;
            };
            current = unwrap_receiver(base);
        }
        false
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
            let has_own_type = class_name.is_some_and(|known| place.field("type").is_some_and(|kind| mentions_type_name(kind.text(), known)));
            let holds_own_value = place.field("value").is_some_and(|value| self.is_own_type_expression(value, declared));
            if has_own_type || holds_own_value {
                self.mark_same_type(name.text());
            }
            return;
        }
        if place.kind() == "for_in_statement" && place.field("right").is_some_and(|iterable| self.is_own_type_expression(iterable, declared)) {
            for name in names_bound_by(place.field("left")) {
                self.mark_same_type(name);
            }
        }
    }

    fn record_callback_own_param(&mut self, call: Place<'source>, declared: &DeclaredNames<'source>) {
        let Some(callee) = call.field("function").filter(|node| node.kind() == "member_expression") else {
            return;
        };
        let property = callee.field("property").map(Place::text).unwrap_or_default();
        if !ITERATING_CALLS.contains(&property) || !callee.field("object").is_some_and(|base| self.is_own_type_expression(base, declared)) {
            return;
        }
        let Some(callback) = call.field("arguments").and_then(|args| args.children().find(|child| child.is_named())).filter(|node| is_function(*node)) else {
            return;
        };
        let index = usize::from(matches!(property, "reduce" | "reduceRight"));
        if let Some(name) = names_bound_by(callback.field("parameters").or_else(|| callback.field("parameter"))).get(index).copied() {
            self.mark_same_type(name);
        }
    }

    fn function_named(&self, name: &str) -> Option<usize> {
        self.functions_by_name.get(name)?.last().copied()?
    }

    fn receiver_named(&self, object: Place<'source>, declared: &DeclaredNames<'source>) -> Option<Receiver> {
        let node = unwrap_receiver(object);
        match node.kind() {
            "this" => self.current_receiver(),
            "identifier" if self.same_type_counts.get(node.text()).is_some_and(|count| *count > 0) => self.current_receiver(),
            "identifier" if self.parameter_counts.get(node.text()).is_none_or(|open_count| *open_count == 0) => declared.receiver_named(node.text()),
            "member_expression" if self.is_own_type_expression(node, declared) => self.current_receiver(),
            _ => None,
        }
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
