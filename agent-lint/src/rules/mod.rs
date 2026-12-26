mod button_labels;
mod effect_hooks;
mod endless_loops;
mod file_length;
mod function_limits;
mod loop_variables;
mod loose_types;
mod names;
mod nested_ternaries;
mod no_comments;
mod no_else;
mod recursion;
mod risky_rust;
mod suppressions;
mod timers;
mod uncapped_loops;

use crate::rule::Rule;

pub const ALL: &[&Rule] = &[
    &no_else::NO_ELSE,
    &no_comments::NO_COMMENTS,
    &names::VAGUE_NAMES,
    &names::BOOLEAN_NAMES,
    &names::DURATION_NAMES,
    &loop_variables::LOOP_VARIABLES,
    &button_labels::BUTTON_LABELS,
    &timers::TIMERS,
    &loose_types::LOOSE_TYPES,
    &effect_hooks::EFFECT_HOOKS,
    &risky_rust::RISKY_RUST,
    &suppressions::SUPPRESSIONS,
    &file_length::FILE_LENGTH,
    &recursion::RECURSION,
    &function_limits::FUNCTION_LIMITS,
    &nested_ternaries::NESTED_TERNARIES,
    &endless_loops::ENDLESS_LOOPS,
    &uncapped_loops::UNCAPPED_LOOPS,
];
