use super::leaks::is_compiler_error;
use super::shown::Owned;
use super::{Answer, Finding, Note, NoteScope, is_leaked_any};
use crate::judge::RuleGrowth;
use crate::linters::reports::UNPARSED_CODE;
use crate::rule::Rule;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

const MAX_LINES_PER_FILE: usize = 5;

#[derive(Default)]
pub struct Compared {
    pub before: Vec<Finding>,
    pub after: Vec<Finding>,
    pub unjudged: Vec<String>,
}

pub fn described(note: &Note) -> String {
    format!("{}: {}", note.linter.name(), note.words)
}

fn unparsed_in(answer: &Answer) -> BTreeSet<String> {
    answer.findings.iter().filter(|finding| finding.code == UNPARSED_CODE).map(|finding| finding.path.clone()).collect()
}

fn notes_of_one_tree_alone(before: &Answer, after: &Answer) -> Vec<Note> {
    let missing_from = |others: &[Note], notes: &[Note]| notes.iter().filter(|note| !others.contains(note)).cloned().collect::<Vec<_>>();
    [missing_from(&after.notes, &before.notes), missing_from(&before.notes, &after.notes)].concat()
}

pub fn compared(before: Answer, after: Answer) -> Compared {
    let one_sided_notes = notes_of_one_tree_alone(&before, &after);
    let [unparsed_before, unparsed_after] = [&before, &after].map(unparsed_in);
    let is_judged_in_both = |finding: &Finding| {
        let is_unproven_type_finding = (is_leaked_any(&finding.code) || is_compiler_error(&finding.code)) && [&before, &after].iter().any(|answer| answer.unresolved_paths.contains(&finding.path));
        let is_unread = finding.code != UNPARSED_CODE && [&unparsed_before, &unparsed_after].iter().any(|unparsed| unparsed.contains(&finding.path));
        !one_sided_notes.iter().any(|note| note.covers(finding)) && !is_unproven_type_finding && !is_unread
    };
    let is_already_noted = |file_path: &&String| after.notes.iter().any(|note| note.scope == NoteScope::LeakedAnyIn((*file_path).clone()));
    let is_a_lost_leak = |finding: &&Finding| is_leaked_any(&finding.code) && after.unresolved_paths.contains(&finding.path);
    let paths_of_lost_leaks: BTreeSet<&String> = before.findings.iter().filter(is_a_lost_leak).map(|finding| &finding.path).filter(|file_path| !is_already_noted(file_path)).collect();
    let lost_leak_notes = paths_of_lost_leaks.into_iter().map(|file_path| format!("{file_path} now uses types that do not resolve, so its leaked any was not compared"));
    let unparsed_notes = unparsed_before.iter().map(|file_path| format!("{file_path} did not parse before this change"));
    let unjudged = after.notes.iter().chain(&before.notes).map(described).chain(unparsed_notes).chain(lost_leak_notes).collect();
    let [earlier, later] = [&before, &after].map(|answer| answer.findings.iter().filter(|finding| is_judged_in_both(finding)).cloned().collect());
    Compared { before: earlier, after: later, unjudged }
}

pub struct CodeGrowth {
    pub rule: &'static Rule,
    pub code: String,
    pub added: i64,
    is_second_reading: bool,
    grown: Vec<(usize, Owned)>,
}

fn identity_of(owned: &Owned) -> (String, String) {
    (owned.finding.path.clone(), owned.finding.message.replace(|letter: char| letter.is_ascii_digit(), ""))
}

fn total_weight(findings: &[Owned]) -> usize {
    findings.iter().map(|owned| owned.weight).sum()
}

fn signed(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

fn grown_findings(before: &[Owned], after: Vec<Owned>) -> Vec<(usize, Owned)> {
    let mut exact_before: HashMap<(String, String, String), VecDeque<usize>> = HashMap::new();
    for (index, owned) in before.iter().enumerate() {
        let (path, message) = identity_of(owned);
        exact_before.entry((path, message, owned.line_text.clone())).or_default().push_back(index);
    }
    let mut consumed = vec![false; before.len()];
    let mut remaining_after = Vec::new();
    let mut grown = Vec::new();
    for owned in after {
        let (path, message) = identity_of(&owned);
        if let Some(before_index) = exact_before.get_mut(&(path, message, owned.line_text.clone())).and_then(VecDeque::pop_front) {
            consumed[before_index] = true;
            let growth = owned.weight.saturating_sub(before[before_index].weight);
            if growth > 0 {
                grown.push((growth, owned));
            }
            continue;
        }
        remaining_after.push(owned);
    }
    let mut earlier_weights: HashMap<(String, String), VecDeque<usize>> = HashMap::new();
    for (_, owned) in before.iter().enumerate().filter(|(index, _)| !consumed[*index]) {
        earlier_weights.entry(identity_of(owned)).or_default().push_back(owned.weight);
    }
    for owned in remaining_after {
        let earlier = earlier_weights.get_mut(&identity_of(&owned)).and_then(VecDeque::pop_front).unwrap_or(0);
        let growth = owned.weight.saturating_sub(earlier);
        if growth > 0 {
            grown.push((growth, owned));
        }
    }
    grown.sort_by_key(|(growth, _)| std::cmp::Reverse(*growth));
    grown
}

type Coded = BTreeMap<(&'static str, String), Vec<Owned>>;

fn by_code(findings: Vec<Owned>) -> Coded {
    let mut coded = Coded::new();
    for owned in findings {
        coded.entry((owned.rule.id, owned.finding.code.clone())).or_default().push(owned);
    }
    coded
}

pub fn growths_by_code(before: Vec<Owned>, after: Vec<Owned>) -> Vec<CodeGrowth> {
    let earlier = by_code(before);
    let growths = by_code(after).into_iter().filter_map(|((rule_id, code), found)| {
        let known = earlier.get(&(rule_id, code.clone())).map(Vec::as_slice).unwrap_or_default();
        let added = signed(total_weight(&found)) - signed(total_weight(known));
        let first = found.first()?;
        let (rule, is_second_reading) = (first.rule, first.is_second_reading);
        (added > 0).then(|| CodeGrowth { rule, code, added, is_second_reading, grown: grown_findings(known, found) })
    });
    growths.collect()
}

fn growths_by_file(growth: CodeGrowth, already_refused: &HashSet<(&'static str, String)>) -> Vec<RuleGrowth> {
    let mut growth_by_file: BTreeMap<String, RuleGrowth> = BTreeMap::new();
    let is_news = |owned: &Owned| !growth.is_second_reading || !already_refused.contains(&(owned.rule.id, owned.finding.path.clone()));
    for (added, owned) in growth.grown.into_iter().filter(|(_, owned)| is_news(owned)) {
        let in_file = growth_by_file.entry(owned.finding.path.clone()).or_insert_with(|| RuleGrowth {
            rule: owned.rule,
            language: owned.language,
            file_path: owned.finding.path.clone(),
            added: 0,
            new_lines: Vec::new(),
            gone_lines: Vec::new(),
            is_second_reading: growth.is_second_reading,
        });
        in_file.added += signed(added);
        if in_file.new_lines.len() < MAX_LINES_PER_FILE {
            in_file.new_lines.push(owned.shown());
        }
    }
    let mut growths: Vec<RuleGrowth> = growth_by_file.into_values().collect();
    let moved = growths.iter().map(|in_file| in_file.added).sum::<i64>() - growth.added;
    if let Some(first) = growths.first().filter(|_| moved > 0) {
        let gone = RuleGrowth { rule: growth.rule, language: first.language, file_path: String::new(), added: -moved, new_lines: Vec::new(), gone_lines: Vec::new(), is_second_reading: false };
        growths.push(gone);
    }
    growths
}

fn without_net_losses(growths: Vec<RuleGrowth>) -> Vec<RuleGrowth> {
    let mut total_by_rule: HashMap<&'static str, i64> = HashMap::new();
    for growth in &growths {
        *total_by_rule.entry(growth.rule.id).or_default() += growth.added;
    }
    growths.into_iter().filter(|growth| total_by_rule[growth.rule.id] > 0).collect()
}

fn refused_places(growths: &[RuleGrowth]) -> impl Iterator<Item = (&'static str, String)> {
    growths.iter().filter(|growth| growth.added > 0).map(|growth| (growth.rule.id, growth.file_path.clone()))
}

pub fn joined(read_here: Vec<RuleGrowth>, linted: Vec<CodeGrowth>) -> Vec<RuleGrowth> {
    let mut growths = without_net_losses(read_here);
    let (second, first): (Vec<_>, Vec<_>) = linted.into_iter().partition(|growth| growth.is_second_reading);
    growths.extend(first.into_iter().flat_map(|growth| growths_by_file(growth, &HashSet::new())));
    let already_refused: HashSet<_> = refused_places(&growths).collect();
    growths.extend(second.into_iter().flat_map(|growth| growths_by_file(growth, &already_refused)));
    growths
}
