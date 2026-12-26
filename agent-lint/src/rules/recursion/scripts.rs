use super::cycles::{Call, reports_of_cycles};
use super::script_names::{DeclaredNames, Receiver, is_class_member, is_function, names_bound_by};
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

const ITERATING_CALLS: [&str; 10] = ["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "reduce", "reduceRight"];

struct OpenFrame<'source> {
    end: usize,
    names: Vec<&'source str>,
    parameters: Vec<&'source str>,
    binds_this: bool,
    is_caller: bool,
}

#[derive(Default)]
struct OpenFrames<'source> {
    frames: Vec<OpenFrame<'source>>,
    functions_by_name: HashMap<&'source str, Vec<Option<usize>>>,
    parameter_counts: HashMap<&'source str, usize>,
    receivers: Vec<Option<Receiver>>,
    callers: Vec<Option<usize>>,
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
            self.receivers.truncate(self.receivers.len() - usize::from(ended.binds_this));
            self.callers.truncate(self.callers.len() - usize::from(ended.is_caller));
        }
    }

    fn bind(&mut self, name: &'source str, function: Option<usize>) {
        self.functions_by_name.entry(name).or_default().push(function);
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
        let caller = declared.name_of(frame.id()).map(|_| frame.id());
        let is_caller = caller.is_some() || declared.is_deferred(frame.id());
        if is_caller {
            self.callers.push(caller);
        }
        self.frames.push(OpenFrame { end: frame.range().end, names, parameters, binds_this, is_caller });
    }

    fn function_named(&self, name: &str) -> Option<usize> {
        self.functions_by_name.get(name)?.last().copied()?
    }

    fn receiver_named(&self, object: Place, declared: &DeclaredNames) -> Option<Receiver> {
        match object.kind() {
            "this" => self.receivers.last().copied()?,
            "identifier" if self.parameter_counts.get(object.text()).is_none_or(|open_count| *open_count == 0) => declared.receiver_named(object.text()),
            _ => None,
        }
    }

    fn target_of(&self, callee: Place, declared: &DeclaredNames) -> Option<usize> {
        if callee.kind() == "identifier" {
            return self.function_named(callee.text());
        }
        let property = callee.field("property").filter(|_| callee.kind() == "member_expression")?;
        declared.member_of(self.receiver_named(callee.field("object")?, declared)?, property.text())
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

pub fn recursion_in_scripts<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let declared = DeclaredNames::of(tree);
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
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
        let Some(caller) = open_frames.callers.last().copied().flatten().filter(|_| place.kind() == "call_expression") else {
            continue;
        };
        let targets = called_places(place).into_iter().filter_map(|called| open_frames.target_of(called, &declared));
        calls.extend(targets.filter_map(|target| Some(Call { caller, caller_name: declared.name_of(caller)?, target, target_name: declared.name_of(target)? })));
    }
    reports_of_cycles(&calls)
}
