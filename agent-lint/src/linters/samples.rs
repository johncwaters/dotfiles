use super::Linting;
use crate::judge::FileChange;
use crate::language::Language;
use crate::rule::{Check, Rule, Stage};

pub struct LinterSample {
    pub rule: &'static Rule,
    pub language: Language,
    pub code: &'static str,
    pub should_be_refused: bool,
}

fn extension_for(language: Language) -> Option<&'static str> {
    match language {
        Language::TypeScript => Some("ts"),
        Language::Tsx => Some("tsx"),
        Language::Python => Some("py"),
        Language::Shell => Some("sh"),
        _ => None,
    }
}

fn is_linted_when(rule: &Rule, language: Language, is_judged_then: fn(Stage) -> bool) -> bool {
    let reads = |check: &Check| matches!(check, Check::Linter(linted) if !linted.is_second_reading && is_judged_then(linted.stage) && linted.linter.languages().contains(&language));
    rule.checks.iter().any(reads)
}

pub fn is_linted(rule: &Rule, language: Language) -> bool {
    is_linted_when(rule, language, |_| true)
}

pub fn linter_samples_of(rules: &[&'static Rule], is_judged_then: fn(Stage) -> bool) -> Vec<LinterSample> {
    let mut samples = Vec::new();
    for rule in rules.iter().copied() {
        let refused = rule.rewrites.iter().map(|rewrite| (rewrite.languages, rewrite.refused, true));
        let rewritten = rule.rewrites.iter().map(|rewrite| (rewrite.languages, rewrite.write, false));
        let passing = rule.passing.iter().map(|sample| (sample.languages, sample.code, false));
        for (languages, code, should_be_refused) in refused.chain(rewritten).chain(passing) {
            let judged = languages.iter().copied().filter(|language| is_linted_when(rule, *language, is_judged_then));
            samples.extend(judged.map(|language| LinterSample { rule, language, code, should_be_refused }));
        }
    }
    samples
}

fn all_write_samples_of(rules: &[&'static Rule]) -> Vec<LinterSample> {
    rules
        .iter()
        .copied()
        .flat_map(|rule| {
            rule.rewrites.iter().flat_map(move |rewrite| {
                rewrite.languages.iter().copied().filter(|language| extension_for(*language).is_some()).map(move |language| LinterSample {
                    rule,
                    language,
                    code: rewrite.write,
                    should_be_refused: false,
                })
            })
        })
        .collect()
}

pub fn failures_at_a_write(rules: &[&'static Rule]) -> Vec<String> {
    let samples = linter_samples_of(rules, |stage| stage == Stage::Write);
    let write_samples = all_write_samples_of(rules);
    let change_of = |(index, sample): (usize, &LinterSample)| {
        let file_path = format!("/nonexistent/sample-{index}.{}", extension_for(sample.language).unwrap_or("txt"));
        FileChange::whole(file_path, String::new(), format!("{}\n", sample.code))
    };
    let changes: Vec<FileChange> = samples.iter().chain(&write_samples).enumerate().map(change_of).collect();
    let found = Linting::start(&changes).map(|linting| linting.growths(rules)).unwrap_or_default();
    let (sample_changes, write_changes) = changes.split_at(samples.len());
    let mut failures: Vec<String> = samples
        .iter()
        .zip(sample_changes)
        .filter_map(|(sample, change)| {
            let is_found_by_a_linter = found.iter().any(|growth| growth.rule.id == sample.rule.id && growth.file_path == change.file_path);
            let is_refused = is_found_by_a_linter || !change.growths_at_a_write(&[sample.rule]).is_empty();
            let expectation = if sample.should_be_refused { "be refused and passed" } else { "pass and was refused" };
            (is_refused != sample.should_be_refused).then(|| format!("{} sample should {expectation} through the linters:\n{}", sample.rule.id, change.whole_content))
        })
        .collect();
    for (sample, change) in write_samples.iter().zip(write_changes) {
        let refused_by: Vec<&str> = found.iter().filter(|growth| growth.file_path == change.file_path).map(|growth| growth.rule.id).collect();
        if !refused_by.is_empty() {
            failures.push(format!("{} write sample was refused by {} through the linters:\n{}", sample.rule.id, refused_by.join(", "), change.whole_content));
        }
    }
    failures
}
