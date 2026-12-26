use crate::language::Language::{Dart, Python, Rust, Tsx, TypeScript};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[Rust],
        refused: "fn draw(left: u32, top: u32, width: u32, height: u32, color: Color, border: Border) {}",
        write: "struct Area { left: u32, top: u32, width: u32, height: u32 }\nfn draw(area: Area, color: Color, border: Border) {}",
    },
    Rewrite { languages: &[Dart], refused: "void draw(int left, int top, int width, int height, Color color, Border border) {}", write: "void draw(Area area, Color color, Border border) {}" },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "function draw(left, top, width, height, color, border) {\n  fill({ left, top, width, height }, color, border);\n}",
        write: "function draw(area, { color, border }) {\n  fill(area, color, border);\n}",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "function showAll(decks) {\n  for (const deck of decks) {\n    if (deck.isOpen) {\n      for (const card of deck.cards) {\n        if (card.isVisible) {\n          if (card.title) {\n            show(card);\n          }\n        }\n      }\n    }\n  }\n}",
        write: "function showAll(decks) {\n  const openCards = decks.filter((deck) => deck.isOpen).flatMap((deck) => deck.cards);\n  for (const card of openCards) {\n    if (card.isVisible && card.title) show(card);\n  }\n}",
    },
    Rewrite {
        languages: &[Python],
        refused: "def draw(left: int, top: int, width: int, height: int, color: Color, border: Border) -> None:\n    fill((left, top, width, height), color, border)",
        write: "def draw(area: Area, color: Color, border: Border) -> None:\n    fill(area, color, border)",
    },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[Rust], code: "impl Canvas for Screen {\n    fn draw(&self, left: u32, top: u32, width: u32, height: u32, color: Color) {}\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "function draw(left, top, width, height, color) {\n  fill({ left, top, width, height }, color);\n}" },
    Passing { languages: &[Dart], code: "class Area {\n  Area(int left, int top, int width, int height, int depth, int turn) {}\n}" },
];
