mod button_labels;
mod constant_conditions;
mod declarations;
mod effect_hooks;
mod endless_loops;
mod file_length;
mod function_limits;
mod hidden_names;
mod known_mistakes;
mod loop_variables;
mod loose_types;
mod names;
mod nested_ternaries;
mod no_comments;
mod no_else;
mod non_null;
mod parameters;
mod python_calls;
mod recursion;
mod risky_rust;
mod suppressions;
mod timers;
mod typed_code;
pub(crate) mod ui_slop;
mod uncapped_loops;
mod unit_tests;
mod unproven_names;
mod whole_repository;

use crate::rule::Rule;

pub use file_length::{FileSummary, growth_of_oversized};
pub use typed_code::is_type_aware_code;

pub const ALL: &[&Rule] = &[
    &no_else::NO_ELSE,
    &no_comments::NO_COMMENTS,
    &names::VAGUE_NAMES,
    &names::BOOLEAN_NAMES,
    &names::DURATION_NAMES,
    &hidden_names::HIDDEN_NAMES,
    &parameters::OVERWRITTEN_PARAMETERS,
    &loop_variables::LOOP_VARIABLES,
    &declarations::VAR,
    &declarations::SHARED_DECLARATIONS,
    &declarations::GLOBAL_STATEMENTS,
    &button_labels::BUTTON_LABELS,
    &button_labels::GENERIC_BUTTON_LABELS,
    &ui_slop::UI_SLOP_STYLES,
    &ui_slop::UI_SLOP_MARKUP,
    &ui_slop::UI_FONT_SIZES,
    &timers::TIMERS,
    &loose_types::LOOSE_TYPES,
    &non_null::NON_NULL_ASSERTIONS,
    &python_calls::MISSING_ANNOTATIONS,
    &effect_hooks::EFFECT_HOOKS,
    &risky_rust::RISKY_RUST,
    &suppressions::SUPPRESSIONS,
    &unit_tests::UNIT_TESTS,
    &python_calls::BLIND_EXCEPTS,
    &python_calls::UNCHECKED_SUBPROCESSES,
    &python_calls::LOST_ASYNC_WORK,
    &file_length::FILE_LENGTH,
    &recursion::RECURSION,
    &function_limits::FUNCTION_LIMITS,
    &nested_ternaries::NESTED_TERNARIES,
    &constant_conditions::CONSTANT_CONDITIONS,
    &endless_loops::ENDLESS_LOOPS,
    &uncapped_loops::UNCAPPED_LOOPS,
    &known_mistakes::KNOWN_MISTAKES,
    &unproven_names::UNUSED_NAMES,
    &unproven_names::UNDEFINED_NAMES,
    &typed_code::LOST_PROMISES,
    &typed_code::LEAKED_ANY,
    &typed_code::OBJECT_TEXT,
    &typed_code::TYPE_ERRORS,
    &whole_repository::REPOSITORY_RULES,
    &whole_repository::IMPORT_CIRCLES,
    &whole_repository::IGNORED_RESULTS,
    &whole_repository::CODE_MUST_PARSE,
];
