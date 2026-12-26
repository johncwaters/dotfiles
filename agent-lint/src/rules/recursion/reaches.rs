use std::collections::HashMap;
use std::ops::Range;

#[derive(Default)]
pub struct Reaches<'source> {
    by_name: HashMap<(usize, &'source str), Vec<Range<usize>>>,
}

impl<'source> Reaches<'source> {
    pub fn add(&mut self, function: usize, name: &'source str, reach: Range<usize>) {
        self.by_name.entry((function, name)).or_default().push(reach);
    }

    pub fn settle(&mut self) {
        for reaches in self.by_name.values_mut() {
            reaches.sort_unstable_by_key(|reach| reach.start);
            let mut furthest_end = 0;
            for reach in reaches {
                furthest_end = reach.end.max(furthest_end);
                reach.end = furthest_end;
            }
        }
    }

    pub fn cover(&self, function: usize, name: &str, offset: usize) -> bool {
        let Some(reaches) = self.by_name.get(&(function, name)) else {
            return false;
        };
        let started = reaches.partition_point(|reach| reach.start <= offset);
        started.checked_sub(1).is_some_and(|last| reaches[last].end > offset)
    }
}
