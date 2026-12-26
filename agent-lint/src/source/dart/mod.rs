mod brackets;
mod functions;
mod measures;

pub use functions::{DartCode, DartFunction};
pub use measures::Measures;

use crate::text::floor_boundary;

const LONGEST_LOOK_BACK: usize = 200;

pub fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

pub fn just_before(code: &str, offset: usize) -> &str {
    &code[floor_boundary(code, offset.saturating_sub(LONGEST_LOOK_BACK))..offset]
}
