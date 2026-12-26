use crate::language::Language;
use crate::rule::{Counting, Report};
use crate::source::comments::CommentLine;
use crate::text::Lines;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub struct FoundLine {
    pub shown: Rc<str>,
    pub is_quoted: bool,
    pub language: Language,
    pub count: usize,
}

#[derive(Default)]
pub struct Findings {
    pub count: usize,
    lines: Vec<FoundLine>,
    exempt_lines: Vec<FoundLine>,
}

#[derive(Default)]
pub struct Growth {
    pub added: i64,
    pub new_lines: Vec<FoundLine>,
    pub gone_lines: Vec<FoundLine>,
}

fn signed(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

fn unmatched(wanted: &[FoundLine], known: impl Iterator<Item = FoundLine>) -> Vec<FoundLine> {
    let mut known_counts: HashMap<Rc<str>, usize> = HashMap::new();
    for line in known {
        *known_counts.entry(line.shown).or_default() += line.count;
    }
    let left_over = wanted.iter().filter_map(|line| {
        let known_count = known_counts.get_mut(&line.shown).map_or(0, |left| {
            let matched = line.count.min(*left);
            *left -= matched;
            matched
        });
        (line.count > known_count).then(|| FoundLine { count: line.count - known_count, ..line.clone() })
    });
    left_over.collect()
}

impl Findings {
    pub fn at(offsets: &[usize], lines: &Lines, language: Language) -> Self {
        let by_line = offsets.chunk_by(|earlier, later| lines.number_of(*earlier) == lines.number_of(*later));
        let found = by_line.map(|on_one_line| FoundLine { shown: Rc::from(lines.trimmed(lines.number_of(on_one_line[0]))), is_quoted: true, language, count: on_one_line.len() });
        Self { count: offsets.len(), lines: found.collect(), exempt_lines: Vec::new() }
    }

    pub fn of_comments(comment_lines: &[CommentLine], language: Language) -> Self {
        let (prose, exempt): (Vec<_>, Vec<_>) =
            comment_lines.iter().map(|line| (line.is_prose, FoundLine { shown: Rc::from(line.text), is_quoted: true, language, count: 1 })).partition(|(is_prose, _)| *is_prose);
        let found = |lines: Vec<(bool, FoundLine)>| lines.into_iter().map(|(_, line)| line).collect::<Vec<_>>();
        Self { count: prose.len(), lines: found(prose), exempt_lines: found(exempt) }
    }

    pub fn reported(reports: &[Report], language: Language) -> Self {
        let lines = reports.iter().map(|report| FoundLine { shown: Rc::from(report.shown.as_str()), is_quoted: false, language, count: report.count });
        Self { count: reports.iter().map(|report| report.count).sum(), lines: lines.collect(), exempt_lines: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0 && self.exempt_lines.is_empty()
    }

    pub fn absorb(&mut self, other: Self) {
        self.count += other.count;
        self.lines.extend(other.lines);
        self.exempt_lines.extend(other.exempt_lines);
    }

    fn every_line(&self) -> impl Iterator<Item = FoundLine> {
        self.lines.iter().chain(&self.exempt_lines).cloned()
    }
}

impl Growth {
    pub fn between(before: &Findings, after: &Findings, counting: Counting) -> Self {
        if counting == Counting::EveryNewLine {
            let new_lines = unmatched(&after.lines, before.every_line());
            let gone_lines = unmatched(&before.lines, after.every_line());
            return Self { added: signed(new_lines.iter().map(|line| line.count).sum()), new_lines, gone_lines };
        }
        let new_lines = unmatched(&after.lines, before.lines.iter().cloned());
        let new_count: usize = new_lines.iter().map(|line| line.count).sum();
        Self { added: (signed(after.count) - signed(before.count)).min(signed(new_count)), new_lines, gone_lines: Vec::new() }
    }

    pub fn of_new_lines(before: &Findings, after: &Findings) -> Self {
        Self { gone_lines: Vec::new(), ..Self::between(before, after, Counting::EveryNewLine) }
    }

    pub fn absorb(&mut self, other: Self) {
        self.added += other.added;
        self.new_lines.extend(other.new_lines);
        self.gone_lines.extend(other.gone_lines);
    }
}
