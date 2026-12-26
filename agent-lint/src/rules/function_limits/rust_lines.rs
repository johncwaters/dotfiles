use crate::source::syntax::{Place, SyntaxTree};
use std::ops::Range;

const COMMENT_KINDS: [&str; 2] = ["line_comment", "block_comment"];

#[derive(Default)]
pub struct CodeLines {
    code_by_line: Vec<Range<usize>>,
    last_line_number: usize,
}

fn code_in(piece: &str, start: usize) -> Option<Range<usize>> {
    let code = piece.trim();
    let code_start = start + piece.len() - piece.trim_start().len();
    (!code.is_empty()).then(|| code_start..code_start + code.len())
}

impl CodeLines {
    pub fn of<'tree>(tree: &'tree SyntaxTree<'tree>) -> Self {
        let mut code_lines = Self::default();
        let mut line_number = 1;
        let mut read_until = 0;
        let end_of_file = tree.text.len()..tree.text.len();
        for comment in tree.outermost_ranges_of(&COMMENT_KINDS).into_iter().chain(std::iter::once(end_of_file)) {
            let mut piece_start = read_until;
            for piece in tree.text[read_until..comment.start].split_inclusive('\n') {
                code_lines.add(line_number, code_in(piece, piece_start));
                piece_start += piece.len();
                line_number += usize::from(piece.ends_with('\n'));
            }
            line_number += tree.text[comment.clone()].matches('\n').count();
            read_until = comment.end;
        }
        code_lines
    }

    fn add(&mut self, line_number: usize, known_code: Option<Range<usize>>) {
        let Some(code) = known_code else {
            return;
        };
        match self.code_by_line.last_mut().filter(|_| self.last_line_number == line_number) {
            Some(line) => line.end = code.end,
            None => self.code_by_line.push(code),
        }
        self.last_line_number = line_number;
    }

    pub fn count_inside(&self, block: Place) -> usize {
        let inside = block.start() + 1..block.range().end - 1;
        let started = self.code_by_line.partition_point(|line| line.start < inside.end);
        started.saturating_sub(self.code_by_line.partition_point(|line| line.end <= inside.start))
    }
}
