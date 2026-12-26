use crate::text::Lines;
use std::collections::HashMap;
use std::rc::Rc;

struct FoundLine {
    shown: Rc<str>,
    count: usize,
}

#[derive(Default)]
pub struct Findings {
    pub count: usize,
    lines: Vec<FoundLine>,
}

#[derive(Default)]
pub struct Growth {
    pub added: i64,
    pub new_lines: Vec<Rc<str>>,
}

fn signed(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

impl Findings {
    pub fn at(offsets: &[usize], lines: &Lines) -> Self {
        let by_line = offsets.chunk_by(|earlier, later| lines.number_of(*earlier) == lines.number_of(*later));
        let found = by_line.map(|on_one_line| FoundLine { shown: Rc::from(lines.trimmed(lines.number_of(on_one_line[0]))), count: on_one_line.len() });
        Self { count: offsets.len(), lines: found.collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl Growth {
    pub fn between(before: &Findings, after: &Findings) -> Self {
        let mut unmatched_before: HashMap<&str, usize> = HashMap::new();
        for line in &before.lines {
            *unmatched_before.entry(&line.shown).or_default() += line.count;
        }
        let mut new_lines = Vec::new();
        let mut unmatched_after = 0;
        for line in &after.lines {
            let known = unmatched_before.entry(&line.shown).or_default();
            let new_count = line.count.saturating_sub(*known);
            *known = known.saturating_sub(line.count);
            unmatched_after += new_count;
            if new_count > 0 {
                new_lines.push(Rc::clone(&line.shown));
            }
        }
        Self { added: (signed(after.count) - signed(before.count)).min(signed(unmatched_after)), new_lines }
    }

    pub fn absorb(&mut self, other: Self) {
        self.added += other.added;
        self.new_lines.extend(other.new_lines);
    }
}
