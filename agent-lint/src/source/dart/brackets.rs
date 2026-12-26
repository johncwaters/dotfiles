use std::collections::HashMap;
use std::ops::Range;

const TERMINATORS: &[u8] = b";,)]}";

#[derive(Default)]
pub struct Brackets {
    partner_by_index: HashMap<usize, usize>,
    enclosing_by_opener: HashMap<usize, usize>,
}

impl Brackets {
    pub fn of(code: &str) -> Self {
        let mut brackets = Self::default();
        let mut open_indexes: Vec<usize> = Vec::new();
        for (index, byte) in code.bytes().enumerate() {
            if matches!(byte, b'(' | b'[' | b'{') {
                brackets.enclosing_by_opener.extend(open_indexes.last().map(|enclosing| (index, *enclosing)));
                open_indexes.push(index);
                continue;
            }
            if !matches!(byte, b')' | b']' | b'}') {
                continue;
            }
            if let Some(open_index) = open_indexes.pop() {
                brackets.partner_by_index.extend([(open_index, index), (index, open_index)]);
            }
        }
        brackets
    }

    pub fn partner_of(&self, index: usize) -> Option<usize> {
        self.partner_by_index.get(&index).copied()
    }

    pub fn enclosing(&self, opener: usize) -> Option<usize> {
        self.enclosing_by_opener.get(&opener).copied()
    }

    pub fn parts_between(&self, code: &str, range: Range<usize>) -> Vec<Range<usize>> {
        let mut parts = Vec::new();
        let mut part_start = range.start;
        let mut index = range.start;
        while index < range.end {
            if let Some(close_index) = self.partner_of(index).filter(|partner| *partner > index) {
                index = close_index + 1;
                continue;
            }
            if code.as_bytes()[index] == b',' {
                parts.push(part_start..index);
                part_start = index + 1;
            }
            index += 1;
        }
        parts.push(part_start..range.end.max(part_start));
        parts.retain(|part| !code[part.clone()].trim().is_empty());
        parts
    }

    pub fn arrow_body_ends(&self, code: &str) -> HashMap<usize, usize> {
        let bytes = code.as_bytes();
        let mut end_by_start = HashMap::new();
        let mut open_starts: Vec<Vec<usize>> = vec![Vec::new()];
        for (index, byte) in bytes.iter().enumerate() {
            let partner = self.partner_of(index);
            if let (true, Some(waiting)) = (TERMINATORS.contains(byte), open_starts.last_mut()) {
                end_by_start.extend(waiting.drain(..).map(|start| (start, index)));
            }
            if partner.is_some_and(|other| other < index) {
                open_starts.pop();
            }
            if partner.is_some_and(|other| other > index) {
                open_starts.push(Vec::new());
            }
            if let (true, Some(waiting)) = (bytes[index..].starts_with(b"=>"), open_starts.last_mut()) {
                waiting.push(index + 2);
            }
        }
        end_by_start.extend(open_starts.into_iter().flatten().map(|start| (start, code.len())));
        end_by_start
    }
}
