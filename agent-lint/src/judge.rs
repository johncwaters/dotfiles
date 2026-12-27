use crate::deadline;
use crate::growth::{Findings, FoundLine, Growth};
use crate::language::{Language, file_name_of};
use crate::linters::Linting;
use crate::repository_lint::after_edit::{EditedFile, growths_after};
use crate::rule::{Counting, Rule};
use crate::source::Reader;
use crate::text::{fingerprint_of, shortened};
use std::collections::BTreeSet;

const A_WRITE: Telling = Telling { max_shown: 3, claim: "it adds" };
const AFTER_AN_EDIT: Telling = Telling { max_shown: 8, claim: "the changed lines hold" };
const A_COMMIT: Telling = Telling { max_shown: 10, claim: "it adds" };
const MAX_SEARCHED_LINES: usize = 64;
const MAX_SHOWN_CHARACTERS: usize = 100;
pub const MAX_JUDGED_BYTES: usize = 1024 * 1024;
const MAX_NAMED_FILES: usize = 3;
pub const IS_TOO_LARGE: &str = "it is larger than 1 MiB";
pub const IS_UNREADABLE: &str = "it cannot be parsed: it is broken, or takes too much time or memory";
const WAS_UNREADABLE: &str = "its earlier version cannot be parsed, so nothing shows what this change adds";

type ReadFindings = fn(&Reader, &str, &[&'static Rule]) -> Option<Vec<Findings>>;

#[derive(Clone)]
pub struct Replaced {
    pub before: String,
    pub after: String,
}

#[derive(Clone)]
pub struct FileChange {
    pub file_path: String,
    pub whole_content: String,
    pub is_whole: bool,
    pub parts: Vec<Replaced>,
    pub supplied: Option<String>,
}

pub struct NewLine {
    pub fingerprint: u64,
    pub shown: String,
    pub count: usize,
}

pub struct GoneLine {
    pub fingerprint: u64,
    pub count: usize,
}

pub struct RuleGrowth {
    pub rule: &'static Rule,
    pub language: Language,
    pub file_path: String,
    pub added: i64,
    pub new_lines: Vec<NewLine>,
    pub gone_lines: Vec<GoneLine>,
    pub is_second_reading: bool,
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

impl NewLine {
    fn of(found: &FoundLine) -> Self {
        Self { fingerprint: fingerprint_of(&found.shown), shown: shortened(&found.shown, MAX_SHOWN_CHARACTERS), count: found.count }
    }
}

fn supplied_lines(new_lines: &[FoundLine], supplied: Option<&str>) -> Vec<NewLine> {
    let mut seen = BTreeSet::new();
    let lines = new_lines.iter().take(MAX_SEARCHED_LINES).filter(|line| !line.is_quoted || supplied.is_none_or(|text| text.contains(&*line.shown)));
    lines.map(NewLine::of).filter(|line| seen.insert(line.shown.clone())).take(A_WRITE.max_shown).collect()
}

fn matching_before(reader: &Reader, before_text: &str, read: ReadFindings, rules: &[&'static Rule], after: &[Findings]) -> Result<Vec<(usize, Findings)>, &'static str> {
    let active_indexes: Vec<usize> = after.iter().enumerate().filter(|(_, found)| !found.is_empty()).map(|(index, _)| index).collect();
    if active_indexes.is_empty() {
        return Ok(Vec::new());
    }
    if before_text.is_empty() {
        return Ok(active_indexes.into_iter().map(|index| (index, Findings::default())).collect());
    }
    let active_rules: Vec<&'static Rule> = active_indexes.iter().map(|&index| rules[index]).collect();
    let before = read(reader, before_text, &active_rules).ok_or(WAS_UNREADABLE)?;
    Ok(active_indexes.into_iter().zip(before).collect())
}

impl FileChange {
    pub fn whole(file_path: String, before: String, after: String) -> Self {
        let whole_content = if after.is_empty() { before.clone() } else { after.clone() };
        Self { file_path, whole_content, is_whole: true, parts: vec![Replaced { before, after }], supplied: None }
    }

    fn is_too_large(&self) -> bool {
        self.parts.iter().any(|part| part.before.len().max(part.after.len()) > MAX_JUDGED_BYTES)
    }

    pub fn growths(&self, rules: &[&'static Rule], losses: Losses) -> Result<Vec<RuleGrowth>, &'static str> {
        if self.is_too_large() && self.reader().is_some() {
            return Err(IS_TOO_LARGE);
        }
        self.growths_read_by(Reader::findings_by_rule, rules, losses)
    }

    pub fn growths_at_a_write(&self, rules: &[&'static Rule]) -> Vec<RuleGrowth> {
        let read = if self.is_too_large() { Reader::file_findings_by_rule } else { Reader::findings_by_rule };
        self.growths_read_by(read, rules, Losses::Ignored).unwrap_or_default()
    }

    fn reader(&self) -> Option<Reader> {
        Reader::for_file(&self.file_path, &self.whole_content)
    }

    fn growth_of(&self, rule: &Rule, reader: &Reader, text_before: &str, (found_before, found_after): (&Findings, &Findings)) -> Growth {
        let replaces_driving_tests = rule.counting == Counting::NetGrowthOfUndrivenTests && self.is_whole && !found_after.is_empty() && reader.has_stopped_driving(text_before);
        if replaces_driving_tests {
            return Growth::of_new_lines(found_before, found_after);
        }
        Growth::between(found_before, found_after, rule.counting)
    }

    fn changed_growths(&self, rules: &[&'static Rule], growths: &[Growth], losses: Losses, file_language: Language) -> Vec<RuleGrowth> {
        let changed = rules.iter().zip(growths).filter(|(_, growth)| growth.added > 0 || (losses == Losses::Counted && (growth.added < 0 || !growth.gone_lines.is_empty())));
        changed.map(|(rule, growth)| self.named(rule, growth, losses, file_language)).collect()
    }

    fn growths_read_by(&self, read: ReadFindings, rules: &[&'static Rule], losses: Losses) -> Result<Vec<RuleGrowth>, &'static str> {
        if deadline::is_expired() {
            return Err(IS_UNREADABLE);
        }
        let Some(reader) = self.reader() else {
            return Ok(Vec::new());
        };
        let mut growths: Vec<Growth> = rules.iter().map(|_| Growth::default()).collect();
        if let [part] = self.parts.as_slice()
            && losses == Losses::Ignored
        {
            let after = read(&reader, &part.after, rules).ok_or(IS_UNREADABLE)?;
            for (index, found_before) in matching_before(&reader, &part.before, read, rules, &after)? {
                growths[index].absorb(self.growth_of(rules[index], &reader, &part.before, (&found_before, &after[index])));
            }
            return Ok(self.changed_growths(rules, &growths, losses, reader.language()));
        }
        for part in &self.parts {
            if deadline::is_expired() {
                return Err(IS_UNREADABLE);
            }
            let after = read(&reader, &part.after, rules).ok_or(IS_UNREADABLE)?;
            let before = read(&reader, &part.before, rules).ok_or(WAS_UNREADABLE)?;
            for ((rule, growth), found) in rules.iter().zip(&mut growths).zip(before.iter().zip(&after)) {
                growth.absorb(self.growth_of(rule, &reader, &part.before, found));
            }
        }
        Ok(self.changed_growths(rules, &growths, losses, reader.language()))
    }

    fn named(&self, rule: &'static Rule, growth: &Growth, losses: Losses, file_language: Language) -> RuleGrowth {
        let may_have_moved = losses == Losses::Counted && rule.counting == Counting::EveryNewLine;
        let new_lines = if may_have_moved { growth.new_lines.iter().map(NewLine::of).collect() } else { supplied_lines(&growth.new_lines, self.supplied.as_deref()) };
        let gone_lines = growth.gone_lines.iter().filter(|_| may_have_moved).map(|line| GoneLine { fingerprint: fingerprint_of(&line.shown), count: line.count });
        RuleGrowth {
            rule,
            language: growth.new_lines.first().map_or(file_language, |line| line.language),
            file_path: self.file_path.clone(),
            added: growth.added,
            new_lines,
            gone_lines: gone_lines.collect(),
            is_second_reading: false,
        }
    }
}

fn indented(code: &str) -> String {
    code.lines().map(|line| format!("    {line}")).collect::<Vec<_>>().join("\n")
}

struct Telling {
    max_shown: usize,
    claim: &'static str,
}

fn refusal_of(rule: &'static Rule, growths: &[&RuleGrowth], telling: &Telling, opening: &str) -> Option<Refusal> {
    let added: i64 = growths.iter().map(|found| found.added).sum();
    let growing: Vec<&&RuleGrowth> = growths.iter().filter(|found| found.added > 0).collect();
    let first = growing.first().filter(|_| added > 0)?;
    let mut seen = BTreeSet::new();
    let shown: Vec<String> = growing.iter().flat_map(|found| &found.new_lines).map(|line| &line.shown).filter(|line| seen.insert(*line)).take(telling.max_shown).cloned().collect();
    let counted = if added == 1 { rule.counted.one } else { rule.counted.many };
    let mut lines = vec![opening.to_owned(), format!("Why: {} {added} {counted}; {}.", telling.claim, rule.why)];
    lines.extend(shown.iter().map(|line| format!("    {line}")));
    lines.push(format!("Instead: {}.", rule.instead));
    if let Some(rewrite) = rule.rewrite_for(first.language) {
        lines.push(format!("  refused:\n{}\n  write:\n{}", indented(rewrite.refused), indented(rewrite.write)));
    }
    let file_paths = unique(growing.iter().map(|found| found.file_path.clone()));
    Some(Refusal { rule, file_paths, added, shown, text: lines.join("\n") })
}

fn refusals_from(growths: &[RuleGrowth], rules: &[&'static Rule], telling: &Telling, opening_for: impl Fn(&Rule, &[&RuleGrowth]) -> String) -> Vec<Refusal> {
    let by_rule = rules.iter().map(|rule| (*rule, growths.iter().filter(|found| found.rule.id == rule.id).collect::<Vec<_>>()));
    by_rule.filter_map(|(rule, found)| refusal_of(rule, &found, telling, &opening_for(rule, &found))).collect()
}

fn unique<Item: PartialEq>(items: impl Iterator<Item = Item>) -> Vec<Item> {
    items.fold(Vec::new(), |mut kept, item| {
        if !kept.contains(&item) {
            kept.push(item);
        }
        kept
    })
}

fn growing_names<'growth>(growths: &[&'growth RuleGrowth], name_of: fn(&'growth str) -> &'growth str) -> String {
    let growing = growths.iter().filter(|found| found.added > 0).map(|found| name_of(&found.file_path));
    unique(growing).into_iter().take(MAX_NAMED_FILES).collect::<Vec<_>>().join(", ")
}

fn without_second_readings(growths: Vec<RuleGrowth>) -> Vec<RuleGrowth> {
    let (second, mut first): (Vec<_>, Vec<_>) = growths.into_iter().partition(|growth| growth.is_second_reading);
    let is_news = |growth: &RuleGrowth| !first.iter().any(|known| known.added > 0 && known.rule.id == growth.rule.id && known.file_path == growth.file_path);
    let news: Vec<RuleGrowth> = second.into_iter().filter(is_news).collect();
    first.extend(news);
    first
}

pub fn refused_writes(changes: &[FileChange], rules: &[&'static Rule]) -> Vec<Refusal> {
    let linting = Linting::start(changes);
    let mut growths: Vec<RuleGrowth> = Vec::new();
    for change in changes {
        if deadline::is_expired() {
            break;
        }
        growths.extend(change.growths_at_a_write(rules));
    }
    growths.extend(linting.into_iter().flat_map(|started| started.growths(rules)));
    refusals_from(&without_second_readings(growths), rules, &A_WRITE, |rule, found| format!("ERROR: {} refused this write to {}.", rule.id, growing_names(found, file_name_of)))
}

pub fn refused_commit(growths: &[RuleGrowth], rules: &[&'static Rule]) -> Vec<Refusal> {
    refusals_from(growths, rules, &A_COMMIT, |rule, found| format!("ERROR: {} refused this commit for {}.", rule.id, growing_names(found, |file_path| file_path)))
}

pub fn refused_edits(edited: &[EditedFile], rules: &[&'static Rule]) -> Vec<Refusal> {
    refusals_from(&without_second_readings(growths_after(edited)), rules, &AFTER_AN_EDIT, |rule, found| {
        format!("ERROR: {} is broken on lines this edit wrote in {}. The edit is saved and the commit refuses what a change adds, so fix it now.", rule.id, growing_names(found, |file_path| file_path))
    })
}
