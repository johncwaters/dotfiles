use crate::judge::MAX_JUDGED_BYTES;
use fancy_regex::{Regex, RegexBuilder};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::OnceLock;

const MAX_STEPS: usize = 64 * MAX_JUDGED_BYTES;

pub struct Pattern {
    source: &'static str,
    compiled: OnceLock<Regex>,
}

pub struct Found<'text> {
    pub range: Range<usize>,
    groups: Vec<&'text str>,
}

impl<'text> Found<'text> {
    pub fn group(&self, number: usize) -> &'text str {
        self.groups.get(number).copied().unwrap_or_default()
    }
}

impl Pattern {
    pub const fn new(source: &'static str) -> Self {
        Self { source, compiled: OnceLock::new() }
    }

    fn regex(&self) -> &Regex {
        self.compiled.get_or_init(|| RegexBuilder::new(self.source).backtrack_limit(MAX_STEPS).build().unwrap_or_else(|failure| panic!("the pattern `{}` does not compile: {failure}", self.source)))
    }

    pub fn removed_from<'text>(&self, text: &'text str) -> Cow<'text, str> {
        self.regex().try_replacen(text, 0, "").unwrap_or(Cow::Borrowed(text))
    }

    pub fn ranges_in(&self, text: &str) -> Vec<Range<usize>> {
        self.regex().find_iter(text).map_while(|found| found.ok().map(|matched| matched.range())).collect()
    }

    pub fn first_in(&self, text: &str) -> Option<Range<usize>> {
        self.regex().find(text).ok().flatten().map(|found| found.range())
    }

    pub fn captures_in<'text>(&self, text: &'text str) -> Vec<Found<'text>> {
        let captured = self.regex().captures_iter(text).map_while(Result::ok);
        let found = captured.filter_map(|captures| {
            let groups = captures.iter().map(|group| group.map_or("", |matched| matched.as_str())).collect();
            captures.get(0).map(|whole| Found { range: whole.range(), groups })
        });
        found.collect()
    }

    pub fn matches(&self, text: &str) -> bool {
        self.regex().is_match(text).unwrap_or(false)
    }
}
