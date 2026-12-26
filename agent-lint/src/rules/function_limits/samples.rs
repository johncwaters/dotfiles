use crate::language::Language::{Dart, Rust};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[Rust],
        refused: "fn draw(left: u32, top: u32, width: u32, height: u32, color: Color, border: Border) {}",
        write: "struct Area { left: u32, top: u32, width: u32, height: u32 }\nfn draw(area: Area, color: Color, border: Border) {}",
    },
    Rewrite { languages: &[Dart], refused: "void draw(int left, int top, int width, int height, Color color, Border border) {}", write: "void draw(Area area, Color color, Border border) {}" },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[Rust], code: "impl Canvas for Screen {\n    fn draw(&self, left: u32, top: u32, width: u32, height: u32, color: Color) {}\n}" },
    Passing { languages: &[Dart], code: "class Area {\n  Area(int left, int top, int width, int height, int depth, int turn) {}\n}" },
];
