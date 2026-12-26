use super::rust_lines::CodeLines;
use super::{COMPLEXITY, LINES, MAY_HOLD_LONG_FUNCTIONS, NESTED_BLOCKS, PARAMETERS};
use crate::rule::Report;
use crate::source::syntax::{Place, SyntaxTree};

const PARAMETER_KINDS: [&str; 3] = ["parameter", "self_parameter", "variadic_parameter"];
const NESTING_ITEMS: [&str; 3] = ["mod_item", "impl_item", "trait_item"];
const NEVER_RESULTS: [&str; 5] = ["Option<", "Vec<", "String", "&", "("];
const MAX_FRAMES_READ: usize = 8;
const CLOSURE: &str = "a closure";

struct Frame<'source> {
    end: usize,
    name: &'source str,
    is_measured: bool,
    returns_a_result: bool,
    branch_count: usize,
    return_count: usize,
}

#[derive(Default)]
struct OpenFrames<'source> {
    frames: Vec<Frame<'source>>,
    nesting_ends: Vec<usize>,
    reports: Vec<Report>,
    code_lines: Option<CodeLines>,
}

fn holder_of(function: Place<'_>) -> Option<Place<'_>> {
    function.parent().and_then(Place::parent)
}

fn is_dictated_elsewhere(function: Place) -> bool {
    let has_foreign_abi = function
        .children()
        .filter(|child| child.kind() == "function_modifiers")
        .flat_map(Place::children)
        .any(|modifier| modifier.kind() == "extern_modifier" && !modifier.text().contains("\"Rust\""));
    let is_dictated_by_its_holder = holder_of(function).is_some_and(|holder| holder.kind() == "foreign_mod_item" || holder.kind() == "impl_item" && holder.field("trait").is_some());
    has_foreign_abi || is_dictated_by_its_holder
}

fn parameter_count(function: Place) -> usize {
    let parameters = function.field("parameters").into_iter().flat_map(Place::children);
    parameters.filter(|child| PARAMETER_KINDS.contains(&child.kind())).count()
}

fn may_return_a_result(function: Place) -> bool {
    let Some(return_type) = function.field("return_type").map(Place::text) else {
        return function.kind() == "closure_expression";
    };
    let is_primitive = return_type.starts_with(|letter: char| letter.is_ascii_lowercase()) && !return_type.contains("::");
    !is_primitive && !NEVER_RESULTS.iter().any(|known| return_type.starts_with(known))
}

fn branches_of(place: Place) -> usize {
    match place.kind() {
        "if_expression" | "for_expression" | "while_expression" | "try_expression" | "await_expression" => 1,
        "match_block" => usize::from(place.children().filter(|child| child.kind() == "match_arm").count() > 1),
        "match_pattern" => usize::from(place.field("condition").is_some()),
        _ => 0,
    }
}

fn frame_of(place: Place<'_>) -> Option<Frame<'_>> {
    let name = match place.kind() {
        "function_item" => place.field("name")?.text(),
        "closure_expression" => CLOSURE,
        "async_block" => "",
        _ => return None,
    };
    Some(Frame { end: place.range().end, name, is_measured: !name.is_empty(), returns_a_result: may_return_a_result(place), branch_count: 0, return_count: 0 })
}

impl<'source> OpenFrames<'source> {
    fn close_before(&mut self, offset: usize) {
        while self.nesting_ends.pop_if(|end| *end <= offset).is_some() {}
        while let Some(ended) = self.frames.pop_if(|frame| frame.end <= offset) {
            let returned = if ended.returns_a_result { ended.return_count } else { ended.return_count / 2 };
            let complexity = (1 + ended.branch_count).saturating_sub(returned);
            self.reports.extend(COMPLEXITY.excess_of(ended.name, complexity).filter(|_| ended.is_measured));
        }
    }

    fn measure_function(&mut self, function: Place<'source>) {
        if self.frames.len() > MAX_FRAMES_READ {
            return;
        }
        let name = function.field("name").map_or("", Place::text);
        let line_count = self.code_lines.as_ref().zip(function.field("body")).map_or(0, |(code_lines, body)| code_lines.count_inside(body));
        self.reports.extend(LINES.excess_of(name, line_count));
        self.reports.extend(PARAMETERS.excess_of(name, parameter_count(function)).filter(|_| !is_dictated_elsewhere(function)));
    }

    fn measure_nesting(&mut self, place: Place<'source>) {
        if self.nesting_ends.len() > NESTED_BLOCKS.max || !NESTING_ITEMS.contains(&place.kind()) && place.kind() != "block" {
            return;
        }
        self.nesting_ends.push(place.range().end);
        let name = self.frames.iter().rev().take(MAX_FRAMES_READ).map(|frame| frame.name).find(|name| !name.is_empty() && *name != CLOSURE).unwrap_or("the file");
        self.reports.extend(NESTED_BLOCKS.excess_of(name, self.nesting_ends.len()));
    }

    fn read(&mut self, place: Place<'source>) {
        self.close_before(place.start());
        if matches!(place.kind(), "function_item" | "function_signature_item") {
            self.measure_function(place);
        }
        self.measure_nesting(place);
        if let Some(frame) = self.frames.last_mut() {
            frame.branch_count += branches_of(place);
            frame.return_count += usize::from(matches!(place.kind(), "return_expression" | "try_expression"));
        }
        self.frames.extend(frame_of(place));
    }
}

pub fn excesses_in_rust<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Report> {
    let can_be_long = tree.is_a_file_of_any(&MAY_HOLD_LONG_FUNCTIONS);
    let mut open_frames = OpenFrames { code_lines: (!can_be_long).then(|| CodeLines::of(tree)), ..OpenFrames::default() };
    tree.places().for_each(|place| open_frames.read(place));
    open_frames.close_before(tree.text.len());
    open_frames.reports
}
