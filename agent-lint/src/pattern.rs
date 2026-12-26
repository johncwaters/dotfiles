use fancy_regex::Regex;
use std::borrow::Cow;
use std::ops::Range;
use std::sync::OnceLock;

pub struct Pattern {
    source: &'static str,
    compiled: OnceLock<Regex>,
}

impl Pattern {
    pub const fn new(source: &'static str) -> Self {
        Self { source, compiled: OnceLock::new() }
    }

    fn regex(&self) -> &Regex {
        self.compiled.get_or_init(|| Regex::new(self.source).unwrap_or_else(|failure| panic!("the pattern `{}` does not compile: {failure}", self.source)))
    }

    pub fn removed_from<'text>(&self, text: &'text str) -> Cow<'text, str> {
        self.regex().try_replacen(text, 0, "").unwrap_or(Cow::Borrowed(text))
    }

    pub fn ranges_in(&self, text: &str) -> Vec<Range<usize>> {
        self.regex().find_iter(text).map_while(|found| found.ok().map(|matched| matched.range())).collect()
    }

    pub fn matches(&self, text: &str) -> bool {
        self.regex().is_match(text).unwrap_or(false)
    }
}
