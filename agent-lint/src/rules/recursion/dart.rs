use super::cycles::{Call, reports_of_cycles};
use super::dart_calls::{DartCall, calls_in};
use super::dart_scopes::{LocalNames, Scope, is_type_named, scopes_in};
use crate::pattern::Pattern;
use crate::rule::Report;
use crate::source::dart::{DartCode, is_name_byte};
use crate::source::masked::MaskedText;
use std::collections::HashMap;

static INTERPOLATION: Pattern = Pattern::new(r#"(?<!\\)\$\{[^{}'"]{0,500}\}"#);

fn is_raw(text: &str, string_start: usize) -> bool {
    let before = &text.as_bytes()[..string_start];
    before.last() == Some(&b'r') && !before.iter().nth_back(1).is_some_and(|byte| is_name_byte(*byte))
}

fn code_with_interpolations(masked: &MaskedText) -> String {
    let mut code = String::with_capacity(masked.code.len());
    for string in masked.strings().filter(|range| !is_raw(masked.text, range.start)) {
        for interpolation in INTERPOLATION.ranges_in(&masked.text[string.clone()]) {
            let (start, end) = (string.start + interpolation.start, string.start + interpolation.end);
            code.push_str(&masked.code[code.len()..start]);
            code.push_str(&format!(" ({})", &masked.text[start + 2..end - 1]));
        }
    }
    code.push_str(&masked.code[code.len()..]);
    code
}

#[derive(Default)]
struct OpenScopes<'code> {
    positions: Vec<usize>,
    callers: Vec<usize>,
    declaring: HashMap<&'code str, Vec<Declared>>,
    parameter_depths: HashMap<&'code str, Vec<usize>>,
}

#[derive(Clone, Copy)]
struct Declared {
    depth: usize,
    target: usize,
}

struct Reader<'code> {
    scopes: Vec<Scope<'code>>,
    locals: LocalNames<'code>,
    functions_by_scope: HashMap<Option<usize>, HashMap<&'code str, usize>>,
}

impl<'code> OpenScopes<'code> {
    fn close_before(&mut self, offset: usize, reader: &Reader<'code>) {
        while let Some(ended) = self.positions.pop_if(|position| reader.scopes[*position].range.end <= offset) {
            self.callers.pop();
            for name in reader.functions_in(Some(ended)).map(|(name, _)| name) {
                self.declaring.entry(name).and_modify(|declared| declared.truncate(declared.len().saturating_sub(1)));
            }
            for name in &reader.scopes[ended].parameter_names {
                self.parameter_depths.entry(name).and_modify(|depths| depths.truncate(depths.len().saturating_sub(1)));
            }
        }
    }

    fn open(&mut self, position: usize, reader: &Reader<'code>) {
        let scope = &reader.scopes[position];
        if scope.type_name.is_some() && !self.positions.is_empty() {
            return;
        }
        self.positions.push(position);
        let depth = self.positions.len();
        self.callers.push(self.callers.last().copied().filter(|_| scope.is_passed_through).unwrap_or(position));
        for (name, target) in reader.functions_in(Some(position)) {
            self.declaring.entry(name).or_default().push(Declared { depth, target });
        }
        for name in &scope.parameter_names {
            self.parameter_depths.entry(name).or_default().push(depth);
        }
    }

    fn target_named(&self, name: &str, reader: &Reader) -> Option<usize> {
        let in_scope = self.declaring.get(name).and_then(|declared| declared.last().copied());
        let depth = in_scope.map_or(0, |declared| declared.depth);
        let deeper = self.positions[depth..].iter().map(|position| &reader.scopes[*position]).find(|scope| scope.type_name.is_none());
        let is_local = deeper.is_some_and(|scope| reader.locals.bind_within(name, &scope.range));
        let is_parameter = self.parameter_depths.get(name).and_then(|depths| depths.last()).is_some_and(|parameter_depth| *parameter_depth > depth);
        if is_local || is_parameter {
            return None;
        }
        in_scope.map(|declared| declared.target).or_else(|| reader.function_in(None, name))
    }

    fn target_of(&self, call: &DartCall, reader: &Reader) -> Option<usize> {
        if call.receiver.is_empty() {
            return self.target_named(call.name, reader);
        }
        let holder = self.positions.first().copied().filter(|position| is_type_named(&reader.scopes[*position], call.receiver))?;
        reader.function_in(Some(holder), call.name).filter(|member| call.receiver == "this" || reader.scopes[*member].is_static)
    }
}

impl<'code> Reader<'code> {
    fn of(dart: &DartCode<'code>) -> Self {
        let mut reader = Self { scopes: scopes_in(dart), locals: LocalNames::of(dart.code), functions_by_scope: HashMap::new() };
        let mut open_positions: Vec<usize> = Vec::new();
        for (position, scope) in reader.scopes.iter().enumerate() {
            while open_positions.pop_if(|open| reader.scopes[*open].range.end <= scope.range.start).is_some() {}
            if let Some(name) = scope.callable_name {
                reader.functions_by_scope.entry(open_positions.last().copied()).or_default().insert(name, position);
            }
            if scope.type_name.is_none() || open_positions.is_empty() {
                open_positions.push(position);
            }
        }
        reader
    }

    fn functions_in(&self, scope: Option<usize>) -> impl Iterator<Item = (&'code str, usize)> {
        self.functions_by_scope.get(&scope).into_iter().flatten().map(|(name, position)| (*name, *position))
    }

    fn function_in(&self, scope: Option<usize>, name: &str) -> Option<usize> {
        self.functions_by_scope.get(&scope)?.get(name).copied()
    }

    fn call_from(&self, open_scopes: &OpenScopes<'code>, call: &DartCall) -> Option<Call<'code>> {
        let caller = *open_scopes.callers.last()?;
        let scope = &self.scopes[caller];
        let caller_name = scope.callable_name?;
        if call.is_statement && scope.first_await.is_some_and(|offset| call.start > offset) {
            return None;
        }
        let target = open_scopes.target_of(call, self)?;
        Some(Call { caller, caller_name, target, target_name: self.scopes[target].callable_name? })
    }
}

pub fn recursion_in_dart(masked: &MaskedText) -> Vec<Report> {
    let code = code_with_interpolations(masked);
    let dart = DartCode::of(&code);
    let reader = Reader::of(&dart);
    let headers = reader.scopes.iter().filter_map(|scope| scope.header_index).collect();
    let mut open_scopes = OpenScopes::default();
    let mut next_scope = 0;
    let mut calls = Vec::new();
    for call in calls_in(&dart, &headers) {
        while let Some(scope) = reader.scopes.get(next_scope).filter(|scope| scope.range.start <= call.start) {
            open_scopes.close_before(scope.range.start, &reader);
            open_scopes.open(next_scope, &reader);
            next_scope += 1;
        }
        open_scopes.close_before(call.start, &reader);
        calls.extend(reader.call_from(&open_scopes, &call));
    }
    reports_of_cycles(&calls)
}
