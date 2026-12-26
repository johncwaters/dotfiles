mod button_labels;
mod loop_variables;
mod names;
mod no_comments;
mod no_else;

use crate::rule::Rule;

pub const ALL: &[&Rule] =
    &[&no_else::NO_ELSE, &no_comments::NO_COMMENTS, &names::VAGUE_NAMES, &names::BOOLEAN_NAMES, &names::DURATION_NAMES, &loop_variables::LOOP_VARIABLES, &button_labels::BUTTON_LABELS];
