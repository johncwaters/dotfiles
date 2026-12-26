use crate::growth::{Findings, Growth};
use crate::language::Language;
use crate::rule::Rule;
use crate::source::Reader;
use crate::text::shortened;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::rc::Rc;

const MAX_SHOWN_LINES: usize = 3;
const MAX_SHOWN_CHARACTERS: usize = 100;
pub const MAX_JUDGED_BYTES: usize = 1024 * 1024;
const MAX_NAMED_FILES: usize = 3;
pub const IS_TOO_LARGE: &str = "it is larger than 1 MiB";
const IS_TOO_COSTLY: &str = "its syntax takes too much time or memory to read";

pub struct Replaced {
    pub before: String,
    pub after: String,
}

pub struct FileChange {
    pub file_path: String,
    pub whole_content: String,
    pub parts: Vec<Replaced>,
    pub supplied: Option<String>,
}

pub struct RuleGrowth {
    pub rule: &'static Rule,
    pub language: Language,
    pub file_path: String,
    pub added: i64,
    pub shown: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Losses {
    Ignored,
    Counted,
}

pub struct Refusal {
    pub rule: &'static Rule,
    pub file_paths: Vec<String>,
    pub added: i64,
    pub shown: Vec<String>,
    pub text: String,
}

fn shown_lines(new_lines: &[Rc<str>], supplied: Option<&str>) -> Vec<String> {
    let supplied_lines: HashSet<&str> = supplied.unwrap_or_default().split('\n').map(str::trim).collect();
    let is_supplied = |line: &str| supplied_lines.contains(line);
    let has_supplied_line = new_lines.iter().any(|line| is_supplied(line));
    let mut seen = BTreeSet::new();
    let worth_showing = new_lines.iter().filter(|line| !has_supplied_line || is_supplied(line)).map(|line| shortened(line, MAX_SHOWN_CHARACTERS));
    worth_showing.filter(|line| seen.insert(line.clone())).take(MAX_SHOWN_LINES).collect()
}

impl FileChange {
    pub fn whole(file_path: String, before: String, after: String) -> Self {
        let whole_content = if after.is_empty() { before.clone() } else { after.clone() };
        Self { file_path, whole_content, parts: vec![Replaced { before, after }], supplied: None }
    }

    fn is_too_large(&self) -> bool {
        self.parts.iter().any(|part| part.before.len().max(part.after.len()) > MAX_JUDGED_BYTES)
    }

    pub fn growths(&self, rules: &[&'static Rule], losses: Losses) -> Result<Vec<RuleGrowth>, &'static str> {
        let Some(reader) = Reader::for_file(&self.file_path, &self.whole_content) else {
            return Ok(Vec::new());
        };
        if self.is_too_large() {
            return Err(IS_TOO_LARGE);
        }
        let mut growths: Vec<Growth> = rules.iter().map(|_| Growth::default()).collect();
        for part in &self.parts {
            let after = reader.findings_by_rule(&part.after, rules).ok_or(IS_TOO_COSTLY)?;
            let has_nothing_to_compare = losses == Losses::Ignored && self.parts.len() == 1 && after.iter().all(Findings::is_empty);
            if has_nothing_to_compare {
                return Ok(Vec::new());
            }
            let before = reader.findings_by_rule(&part.before, rules).ok_or(IS_TOO_COSTLY)?;
            for (growth, (found_before, found_after)) in growths.iter_mut().zip(before.iter().zip(&after)) {
                growth.absorb(Growth::between(found_before, found_after));
            }
        }
        let counted = rules.iter().zip(growths).filter(|(_, growth)| growth.added > 0 || (losses == Losses::Counted && growth.added < 0));
        let named = counted.map(|(rule, growth)| RuleGrowth {
            rule,
            language: reader.language,
            file_path: self.file_path.clone(),
            added: growth.added,
            shown: shown_lines(&growth.new_lines, self.supplied.as_deref()),
        });
        Ok(named.collect())
    }
}

fn indented(code: &str) -> String {
    code.lines().map(|line| format!("    {line}")).collect::<Vec<_>>().join("\n")
}

fn file_name_of(file_path: &str) -> &str {
    Path::new(file_path).file_name().and_then(|name| name.to_str()).unwrap_or(file_path)
}

fn refusal_of(rule: &'static Rule, growths: &[&RuleGrowth], opening: &str) -> Option<Refusal> {
    let added: i64 = growths.iter().map(|found| found.added).sum();
    let growing: Vec<&&RuleGrowth> = growths.iter().filter(|found| found.added > 0).collect();
    let first = growing.first().filter(|_| added > 0)?;
    let mut seen = BTreeSet::new();
    let shown: Vec<String> = growing.iter().flat_map(|found| &found.shown).filter(|line| seen.insert(*line)).take(MAX_SHOWN_LINES).cloned().collect();
    let counted = if added == 1 { rule.counted.one } else { rule.counted.many };
    let mut lines = vec![opening.to_owned(), format!("Why: it adds {added} {counted}; {}.", rule.why)];
    lines.extend(shown.iter().map(|line| format!("    {line}")));
    lines.push(format!("Instead: {}.", rule.instead));
    if let Some(rewrite) = rule.rewrite_for(first.language) {
        lines.push(format!("  refused:\n{}\n  write:\n{}", indented(rewrite.refused), indented(rewrite.write)));
    }
    let file_paths = growing.iter().map(|found| found.file_path.clone()).collect();
    Some(Refusal { rule, file_paths, added, shown, text: lines.join("\n") })
}

fn refusals_from(growths: &[RuleGrowth], rules: &[&'static Rule], opening_for: impl Fn(&Rule, &[&RuleGrowth]) -> String) -> Vec<Refusal> {
    let by_rule = rules.iter().map(|rule| (*rule, growths.iter().filter(|found| found.rule.id == rule.id).collect::<Vec<_>>()));
    by_rule.filter_map(|(rule, found)| refusal_of(rule, &found, &opening_for(rule, &found))).collect()
}

fn growing_names<'growth>(growths: &[&'growth RuleGrowth], name_of: fn(&'growth str) -> &'growth str) -> String {
    let growing = growths.iter().filter(|found| found.added > 0).map(|found| name_of(&found.file_path));
    growing.take(MAX_NAMED_FILES).collect::<Vec<_>>().join(", ")
}

pub fn refused_writes(changes: &[FileChange], rules: &[&'static Rule]) -> Vec<Refusal> {
    let growths: Vec<RuleGrowth> = changes.iter().filter_map(|change| change.growths(rules, Losses::Ignored).ok()).flatten().collect();
    refusals_from(&growths, rules, |rule, found| format!("ERROR: {} refused this write to {}.", rule.id, growing_names(found, file_name_of)))
}

pub fn refused_commit(growths: &[RuleGrowth], rules: &[&'static Rule]) -> Vec<Refusal> {
    refusals_from(growths, rules, |rule, found| format!("ERROR: {} refused this commit for {}.", rule.id, growing_names(found, |file_path| file_path)))
}
