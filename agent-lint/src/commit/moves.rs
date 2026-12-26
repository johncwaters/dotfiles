use crate::judge::{NewLine, RuleGrowth};
use crate::rule::Counting;
use std::collections::HashMap;

type RuleLine = (&'static str, u64);

fn gone_counts_of(growths: &[RuleGrowth]) -> HashMap<RuleLine, usize> {
    let mut gone_counts: HashMap<RuleLine, usize> = HashMap::new();
    for growth in growths {
        for line in &growth.gone_lines {
            *gone_counts.entry((growth.rule.id, line.fingerprint)).or_default() += line.count;
        }
    }
    gone_counts
}

fn take_moved(line: NewLine, rule_id: &'static str, gone_counts: &mut HashMap<RuleLine, usize>) -> Option<NewLine> {
    let Some(left) = gone_counts.get_mut(&(rule_id, line.fingerprint)) else {
        return Some(line);
    };
    let moved = line.count.min(*left);
    *left -= moved;
    (line.count > moved).then(|| NewLine { count: line.count - moved, ..line })
}

pub fn without_moved_lines(growths: Vec<RuleGrowth>) -> Vec<RuleGrowth> {
    let mut gone_counts = gone_counts_of(&growths);
    let settled = growths.into_iter().map(|growth| {
        if growth.rule.counting != Counting::EveryNewLine {
            return growth;
        }
        let new_lines: Vec<NewLine> = growth.new_lines.into_iter().filter_map(|line| take_moved(line, growth.rule.id, &mut gone_counts)).collect();
        let added = i64::try_from(new_lines.iter().map(|line| line.count).sum::<usize>()).unwrap_or(i64::MAX);
        RuleGrowth { added, new_lines, ..growth }
    });
    settled.collect()
}
