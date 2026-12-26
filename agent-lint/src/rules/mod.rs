mod no_comments;
mod no_else;

use crate::rule::Rule;

pub const ALL: &[&Rule] = &[&no_else::NO_ELSE, &no_comments::NO_COMMENTS];
