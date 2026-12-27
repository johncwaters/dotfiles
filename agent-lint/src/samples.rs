use crate::language::Language;
use crate::linters::{codes_no_linter_reports, is_linted};
use crate::rule::{Check, Rule};
use crate::rules;
use crate::source::Reader;
use crate::source::syntax::{has_syntax_errors, is_known_kind};

fn sample_failure(rule: &'static Rule, language: Language, code: &str, should_be_refused: bool) -> Option<String> {
    let label = format!("{} {} sample `{}`", rule.id, language.name(), code.lines().next().unwrap_or_default());
    if language.grammar().is_some_and(|grammar| has_syntax_errors(code, &grammar)) {
        return Some(format!("{label} has syntax errors"));
    }
    let found_count: usize = Reader::for_sample(language, code).findings_by_rule(code, &[rule]).unwrap_or_default().iter().map(|findings| findings.count).sum();
    match (should_be_refused, found_count == 0) {
        (true, true) if is_linted(rule, language) => None,
        (true, true) => Some(format!("{label} should be refused and passed")),
        (false, false) => Some(format!("{label} should pass and was refused {found_count} time(s)")),
        _ => None,
    }
}

fn rewrite_sample_failure(rule: &'static Rule, language: Language, code: &str) -> Option<String> {
    let label = format!("{} {} write sample `{}`", rule.id, language.name(), code.lines().next().unwrap_or_default());
    if language.grammar().is_some_and(|grammar| has_syntax_errors(code, &grammar)) {
        return Some(format!("{label} has syntax errors"));
    }
    let findings = Reader::for_sample(language, code).findings_by_rule(code, rules::ALL).unwrap_or_default();
    let refused_by: Vec<&str> = rules::ALL.iter().zip(findings).filter(|(_, found)| found.count > 0).map(|(checked, _)| checked.id).collect();
    (!refused_by.is_empty()).then(|| format!("{label} should pass every rule and was refused by {}", refused_by.join(", ")))
}

fn unknown_kinds(rule: &Rule) -> Vec<String> {
    let mut failures = Vec::new();
    for check in rule.checks {
        let Check::Nodes { languages, node_kinds, .. } = check else {
            continue;
        };
        for (language, grammar) in languages.iter().filter_map(|language| Some((language, language.grammar()?))) {
            let unknown = node_kinds.iter().filter(|node_kind| !is_known_kind(&grammar, node_kind));
            failures.extend(unknown.map(|node_kind| format!("{} names `{node_kind}`, which the {} grammar does not have", rule.id, language.name())));
        }
    }
    failures
}

pub fn failures_of(rule: &'static Rule) -> Vec<String> {
    let refused = rule.rewrites.iter().flat_map(|rewrite| rewrite.languages.iter().filter_map(|language| sample_failure(rule, *language, rewrite.refused, true)));
    let rewritten = rule.rewrites.iter().flat_map(|rewrite| rewrite.languages.iter().filter_map(|language| rewrite_sample_failure(rule, *language, rewrite.write)));
    let passing = rule.passing.iter().flat_map(|sample| sample.languages.iter().filter_map(|language| sample_failure(rule, *language, sample.code, false)));
    let judges_code = |language: &Language| !matches!(rule.check_for(*language), Some(Check::FileReports { .. }));
    let without_rewrite = rule.languages().into_iter().filter(|language| judges_code(language) && rule.rewrite_for(*language).is_none());
    let mut failures: Vec<String> = refused.chain(rewritten).chain(passing).collect();
    failures.extend(without_rewrite.map(|language| format!("{} checks {} and shows no rewrite for it", rule.id, language.name())));
    failures.extend(unknown_kinds(rule));
    failures.extend(codes_no_linter_reports(rule));
    failures
}
