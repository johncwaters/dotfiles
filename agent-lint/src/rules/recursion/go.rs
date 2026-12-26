use super::cycles::{Call, reports_of_cycles};
use super::go_names::{DeclaredNames, receiver_of};
use crate::pattern::Pattern;
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};
use crate::text::{floor_boundary, is_word_byte};
use std::collections::HashMap;

const MAX_NAME_BYTES: usize = 200;

static ITERATING_CALL: Pattern =
    Pattern::new(r"(?:^|\W)(?:(?:Each|Filter|ForEach|Inspect|Iterate|Map|Range|Visit|Walk)(?:[A-Z]\w*)?|(?:Contains|Delete|Index|Sort|SortStable)Func|Do|Slice|SliceStable)$");

struct OpenFrame<'source> {
    end: usize,
    literal_name: Option<&'source str>,
}

#[derive(Default)]
struct OpenFrames<'source> {
    function: Option<Place<'source>>,
    frames: Vec<OpenFrame<'source>>,
    callers: Vec<Option<usize>>,
    literals_by_name: HashMap<&'source str, Vec<Place<'source>>>,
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
    if matches!(callee.kind(), "generic_type" | "index_expression") { callee.first_child() } else { Some(callee) }
}

impl<'source> OpenFrames<'source> {
    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            self.callers.pop();
            if let Some(literals) = ended.literal_name.and_then(|name| self.literals_by_name.get_mut(name)) {
                literals.pop();
            }
        }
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
        self.callers.push(name.map(|_| place.id()));
        self.frames.push(OpenFrame { end: place.range().end, literal_name });
    }

    fn target_named(&self, name: &str, function: Place, declared: &DeclaredNames) -> Option<usize> {
        let literal = self.literals_by_name.get(name).and_then(|literals| literals.last());
        let scope = literal.copied().unwrap_or(function);
        if declared.is_declared_in(name, &scope.range()) {
            return None;
        }
        literal.map_or_else(|| declared.function_on("", name), |known| Some(known.id()))
    }

    fn target_of(&self, call: Place, declared: &DeclaredNames) -> Option<usize> {
        let (callee, function) = (callee_of(call)?, self.function?);
        match callee.kind() {
            "identifier" | "type_identifier" => self.target_named(callee.text(), function, declared),
            "selector_expression" => {
                let receiver = receiver_of(function);
                let operand = callee.field("operand").filter(|operand| operand.kind() == "identifier" && Some(operand.text()) == receiver.name)?;
                let is_replaced = declared.is_replaced_at(operand.text(), call.start());
                declared.function_on(receiver.type_name, callee.field("field")?.text()).filter(|_| !is_replaced)
            }
            _ => None,
        }
    }
}

pub fn recursion_in_go<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let declared = DeclaredNames::of(tree);
    let mut open_frames = OpenFrames::default();
    let mut calls = Vec::new();
    for place in tree.places() {
        open_frames.close_before(place.start());
        open_frames.open(place, &declared);
        let Some(caller) = open_frames.callers.last().copied().flatten().filter(|_| matches!(place.kind(), "call_expression" | "type_conversion_expression")) else {
            continue;
        };
        let target = open_frames.target_of(place, &declared);
        calls.extend(target.and_then(|known| Some(Call { caller, caller_name: declared.name_of(caller)?, target: known, target_name: declared.name_of(known)? })));
    }
    reports_of_cycles(&calls)
}
