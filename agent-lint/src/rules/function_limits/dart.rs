use super::{COMPLEXITY, LINES, MAY_HOLD_LONG_FUNCTIONS, NESTED_BLOCKS, PARAMETERS};
use crate::rule::Report;
use crate::source::dart::{DartCode, DartFunction, Measures};
use crate::source::masked::MaskedText;

fn excesses_of(function: &DartFunction, measures: Measures, can_be_long: bool) -> impl Iterator<Item = Report> {
    let name = if function.name.is_empty() { "a function literal" } else { function.name };
    let line_count = if can_be_long { 0 } else { measures.line_count };
    let parameter_count = if function.has_dictated_parameters { 0 } else { measures.parameter_count };
    let excesses =
        [LINES.excess_of(name, line_count), PARAMETERS.excess_of(name, parameter_count), NESTED_BLOCKS.excess_of(name, measures.block_depth), COMPLEXITY.excess_of(name, measures.complexity)];
    excesses.into_iter().flatten()
}

pub fn excesses_in_dart(masked: &MaskedText) -> Vec<Report> {
    let dart = DartCode::of(&masked.code);
    let can_be_long = masked.file_kinds.include_any_of(&MAY_HOLD_LONG_FUNCTIONS);
    dart.functions.iter().zip(Measures::of_functions(&dart)).flat_map(|(function, measures)| excesses_of(function, measures, can_be_long)).collect()
}
