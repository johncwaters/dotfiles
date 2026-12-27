use super::Linter;
use super::kea::KeaShadows;
use super::owners::{Owner, Owners};
use super::oxlint_filter::{OxlintContext, needs_ast_context};
use super::reports::Reading;
use super::workspace::Side;
use super::{LintedFile, Weight};
use crate::deadline;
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
pub const NO_SHADOW_CODE: &str = "eslint(no-shadow)";

pub struct Reported<'finding> {
    pub linter: Linter,
    pub code: &'finding str,
    pub line: usize,
    pub offset: Option<usize>,
    pub outer_offset: Option<usize>,
    pub message: &'finding str,
}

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

pub fn adjusted_message<'finding>(reported: Reported<'finding>, lines: &Lines<'_>, kea_shadows: &KeaShadows, oxlint_context: &OxlintContext) -> Option<Cow<'finding, str>> {
    if reported.linter == Linter::Oxlint && ((reported.code == NO_SHADOW_CODE && kea_shadows.is_exempt(reported.offset, reported.outer_offset)) || oxlint_context.skips(reported.code, reported.offset))
    {
        return None;
    }
    if reported.linter != Linter::Oxlint || reported.code != MAX_PARAMS_CODE || !has_typescript_this_parameter(lines, reported.line) {
        return Some(Cow::Borrowed(reported.message));
    }
    let numbers = numbers_in(reported.message);
    let [.., measured, limit] = numbers.as_slice() else {
        return Some(Cow::Borrowed(reported.message));
    };
    let adjusted = measured.saturating_sub(1);
    (adjusted > *limit).then(|| Cow::Owned(reported.message.replacen(&format!("({measured})"), &format!("({adjusted})"), 1)))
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

fn is_ast_filtered_finding(linter: Linter, code: &str) -> bool {
    linter == Linter::Oxlint && (code == NO_SHADOW_CODE || needs_ast_context(code))
}

fn growths_in(reading: &Reading, index: usize, file: &LintedFile, rules: &[&'static Rule]) -> Vec<RuleGrowth> {
    let owners = Owners::at_a_write_of(file.path, rules, reading.linter);
    let (lines_before, lines_after) = (Lines::of(file.before), Lines::of(file.after));
    let has_shadow = reading.linter == Linter::Oxlint && reading.findings.iter().any(|finding| finding.file_index == index && finding.code == NO_SHADOW_CODE);
    let has_ast_before = reading.linter == Linter::Oxlint && reading.findings.iter().any(|finding| finding.file_index == index && finding.side == Side::Before && needs_ast_context(&finding.code));
    let has_ast_after = reading.linter == Linter::Oxlint && reading.findings.iter().any(|finding| finding.file_index == index && finding.side == Side::After && needs_ast_context(&finding.code));
    let needs_ast = has_shadow || has_ast_before || has_ast_after;
    let is_expired_before_ast = needs_ast && deadline::is_expired();
    let kea_before = if has_shadow && !is_expired_before_ast { KeaShadows::in_source(file.language, file.before) } else { KeaShadows::default() };
    let kea_after = if has_shadow && !is_expired_before_ast { KeaShadows::in_source(file.language, file.after) } else { KeaShadows::default() };
    let context_before = if has_ast_before && !is_expired_before_ast { OxlintContext::of(file.path, file.language, file.before) } else { OxlintContext::default() };
    let context_after = if has_ast_after && !is_expired_before_ast { OxlintContext::of(file.path, file.language, file.after) } else { OxlintContext::default() };
    let is_ast_skipped = is_expired_before_ast || (needs_ast && deadline::is_expired());
    let mut reports_by_code: BTreeMap<(&str, &str), (&'static Rule, Reports)> = BTreeMap::new();
    for finding in reading.findings.iter().filter(|finding| finding.file_index == index) {
        if is_ast_skipped && is_ast_filtered_finding(reading.linter, &finding.code) {
            continue;
        }
        let is_after = finding.side == Side::After;
        let source_lines = if is_after { &lines_after } else { &lines_before };
        let kea_shadows = if is_after { &kea_after } else { &kea_before };
        let oxlint_context = if is_after { &context_after } else { &context_before };
        let line = line_text(source_lines, finding.line);
        let reported = Reported { linter: reading.linter, code: &finding.code, line: finding.line, offset: finding.offset, outer_offset: finding.outer_offset, message: &finding.message };
        let Some(message) = adjusted_message(reported, source_lines, kea_shadows, oxlint_context) else {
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
