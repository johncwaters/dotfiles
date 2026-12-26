use super::Linter;
use super::owners::{Owner, Owners};
use super::reports::Reading;
use super::workspace::Side;
use super::{LintedFile, Weight};
use crate::growth::{Findings, Growth};
use crate::judge::{NewLine, RuleGrowth};
use crate::language::Language;
use crate::rule::{Counting, Report, Rule};
use crate::text::{Lines, fingerprint_of, floor_boundary, is_word_at, shortened};
use std::borrow::Cow;
use std::collections::BTreeMap;

const MAX_SHOWN_CODE_CHARACTERS: usize = 100;
const MAX_SHOWN_MESSAGE_CHARACTERS: usize = 160;
const MAX_KEPT_LINES: usize = 64;
const MAX_HEADER_SCAN_BYTES: usize = 1024;
const MAX_PARAMS_CODE: &str = "eslint(max-params)";

#[derive(Default)]
struct Reports {
    before: Vec<Report>,
    after: Vec<Report>,
    message_by_line: BTreeMap<String, String>,
    is_second_reading: bool,
}

fn numbers_in(message: &str) -> Vec<usize> {
    message.split(|letter: char| !letter.is_ascii_digit()).filter_map(|digits| digits.parse().ok()).collect()
}

fn first_parameter_after_generics(header: &str) -> Option<&str> {
    let mut angle_depth = 0usize;
    for (index, byte) in header.bytes().enumerate() {
        match byte {
            b'<' => angle_depth += 1,
            b'>' => angle_depth = angle_depth.saturating_sub(1),
            b'(' if angle_depth == 0 => return Some(header[index + 1..].trim_start()),
            _ => {}
        }
    }
    None
}

fn has_typescript_this_parameter(lines: &Lines<'_>, line: usize) -> bool {
    let Some(start) = lines.start_of(line) else {
        return false;
    };
    let text = lines.text();
    let end = floor_boundary(text, start.saturating_add(MAX_HEADER_SCAN_BYTES));
    let Some(first_param) = first_parameter_after_generics(&text[start..end]) else {
        return false;
    };
    is_word_at(first_param, 0, "this") && first_param["this".len()..].trim_start().starts_with(':')
}

pub fn adjusted_message<'message>(linter: Linter, code: &str, lines: &Lines<'_>, line: usize, message: &'message str) -> Option<Cow<'message, str>> {
    if linter != Linter::Oxlint || code != MAX_PARAMS_CODE || !has_typescript_this_parameter(lines, line) {
        return Some(Cow::Borrowed(message));
    }
    let numbers = numbers_in(message);
    let [.., measured, limit] = numbers.as_slice() else {
        return Some(Cow::Borrowed(message));
    };
    let adjusted = measured.saturating_sub(1);
    (adjusted > *limit).then(|| Cow::Owned(message.replacen(&format!("({measured})"), &format!("({adjusted})"), 1)))
}

pub fn weight_of(message: &str, weight: Weight) -> usize {
    match (weight, numbers_in(message).as_slice()) {
        (Weight::PastItsLimit, [.., measured, limit]) => measured.saturating_sub(*limit).max(1),
        _ => 1,
    }
}

pub fn line_text<'text>(lines: &Lines<'text>, number: usize) -> &'text str {
    if number == 0 || number > lines.count() { "" } else { lines.trimmed(number - 1) }
}

pub fn growth_language(file_language: Language) -> Language {
    match file_language {
        Language::Markup | Language::Astro => Language::TypeScript,
        language => language,
    }
}

fn shown_with(line: &str, message: &str) -> String {
    let code = shortened(line, MAX_SHOWN_CODE_CHARACTERS);
    let explained = shortened(message, MAX_SHOWN_MESSAGE_CHARACTERS);
    format!("{code}\n      ^ {explained}")
}

fn growth_of(rule: &'static Rule, file: &LintedFile, reports: &Reports) -> Option<RuleGrowth> {
    let language = growth_language(file.language);
    let growth = Growth::between(&Findings::reported(&reports.before, language), &Findings::reported(&reports.after, language), Counting::NetGrowth);
    let new_lines = growth.new_lines.iter().take(MAX_KEPT_LINES).map(|line| {
        let shown = shown_with(&line.shown, reports.message_by_line.get(&*line.shown).map(String::as_str).unwrap_or_default());
        NewLine { fingerprint: fingerprint_of(&line.shown), shown, count: line.count }
    });
    (growth.added > 0).then(|| RuleGrowth {
        rule,
        language,
        file_path: file.path.to_owned(),
        added: growth.added,
        new_lines: new_lines.collect(),
        gone_lines: Vec::new(),
        is_second_reading: reports.is_second_reading,
    })
}

fn growths_in(reading: &Reading, index: usize, file: &LintedFile, rules: &[&'static Rule]) -> Vec<RuleGrowth> {
    let owners = Owners::at_a_write_of(file.path, rules, reading.linter);
    let (lines_before, lines_after) = (Lines::of(file.before), Lines::of(file.after));
    let mut reports_by_code: BTreeMap<(&str, &str), (&'static Rule, Reports)> = BTreeMap::new();
    for finding in reading.findings.iter().filter(|finding| finding.file_index == index) {
        let is_after = finding.side == Side::After;
        let source_lines = if is_after { &lines_after } else { &lines_before };
        let line = line_text(source_lines, finding.line);
        let Some(message) = adjusted_message(reading.linter, &finding.code, source_lines, finding.line, &finding.message) else {
            continue;
        };
        let Some(Owner { rule, weight, is_second_reading }) = owners.owner_of(&finding.code, line, &file.kinds) else {
            continue;
        };
        let (_, reports) = reports_by_code.entry((&finding.code, rule.id)).or_insert_with(|| (rule, Reports { is_second_reading, ..Reports::default() }));
        let report = Report { count: weight_of(&message, weight), shown: line.to_owned() };
        if !is_after {
            reports.before.push(report);
            continue;
        }
        reports.message_by_line.entry(line.to_owned()).or_insert_with(|| message.into_owned());
        reports.after.push(report);
    }
    reports_by_code.values().filter_map(|(rule, reports)| growth_of(rule, file, reports)).collect()
}

pub fn growths_of(index: usize, file: &LintedFile, readings: &[Reading], rules: &[&'static Rule]) -> Vec<RuleGrowth> {
    let judged = readings.iter().filter(|reading| reading.has_read(index));
    judged.flat_map(|reading| growths_in(reading, index, file, rules)).collect()
}
