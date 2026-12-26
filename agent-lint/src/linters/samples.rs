use super::{Linting, missing_linters};
use crate::judge::FileChange;
use crate::language::Language;
use crate::rule::{Check, Rule};

struct Sample {
    rule: &'static Rule,
    should_be_refused: bool,
    change: FileChange,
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

pub fn is_linted(rule: &Rule, language: Language) -> bool {
    rule.checks.iter().any(|check| matches!(check, Check::Linter(linted) if !linted.is_second_reading && linted.linter.languages().contains(&language)))
}

fn sample_codes(rule: &'static Rule) -> Vec<(Language, &'static str, bool)> {
    let rewrites = rule.rewrites.iter().flat_map(|rewrite| rewrite.languages.iter().flat_map(|language| [(*language, rewrite.refused, true), (*language, rewrite.write, false)]));
    let passing = rule.passing.iter().flat_map(|sample| sample.languages.iter().map(|language| (*language, sample.code, false)));
    rewrites.chain(passing).filter(|(language, ..)| is_linted(rule, *language)).collect()
}

fn samples_of(rules: &[&'static Rule]) -> Vec<Sample> {
    let codes = rules.iter().flat_map(|rule| sample_codes(rule).into_iter().map(move |sample| (*rule, sample)));
    let samples = codes.enumerate().filter_map(|(index, (rule, (language, code, should_be_refused)))| {
        let file_path = format!("/nonexistent/sample-{index}.{}", extension_for(language)?);
        Some(Sample { rule, should_be_refused, change: FileChange::whole(file_path, String::new(), format!("{code}\n")) })
    });
    samples.collect()
}

pub fn failures_through_linters(rules: &[&'static Rule]) -> Vec<String> {
    let missing = missing_linters();
    if !missing.is_empty() {
        return vec![format!("not installed, so their samples were not run: {}", missing.join(", "))];
    }
    let samples = samples_of(rules);
    let changes: Vec<FileChange> = samples.iter().map(|sample| sample.change.clone()).collect();
    let found = Linting::start(&changes).map(|linting| linting.growths(rules)).unwrap_or_default();
    let failures = samples.iter().filter_map(|sample| {
        let Sample { rule, should_be_refused, change } = sample;
        let is_found_by_a_linter = found.iter().any(|growth| growth.rule.id == rule.id && growth.file_path == change.file_path);
        let is_refused = is_found_by_a_linter || !change.growths_at_a_write(&[rule]).is_empty();
        let expectation = if *should_be_refused { "be refused and passed" } else { "pass and was refused" };
        (is_refused != *should_be_refused).then(|| format!("{} sample should {expectation} through the linters:\n{}", rule.id, change.whole_content))
    });
    failures.collect()
}
