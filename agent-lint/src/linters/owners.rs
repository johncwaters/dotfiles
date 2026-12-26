use super::commands::{general_codes_of, limit_codes_of};
use super::{Linted, Linter, Weight};
use crate::file_kind::FileKinds;
use crate::rule::{Check, Rule};
use std::path::Path;

const HALF_WRITTEN_SCRIPT: &[&str] = &["eslint(no-unused-vars)", "eslint(no-unused-private-class-members)", "eslint(no-unused-labels)", "eslint(no-unassigned-vars)"];
const HALF_WRITTEN_PYTHON: &[&str] = &["B007", "F401", "F405", "F811", "F821", "F822", "F823", "F841", "F842"];
const OFTEN_MEANT_SCRIPT: &[&str] = &["eslint(no-control-regex)", "typescript(triple-slash-reference)"];
const OFTEN_MEANT_PYTHON: &[&str] = &["B008", "F704"];
const BIOME_CONFIG_NAMES: [&str; 4] = ["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];
const RUFF_CONFIG_NAMES: [&str; 2] = ["ruff.toml", ".ruff.toml"];
const RUFF_TABLE: &str = "[tool.ruff";

pub struct Owner {
    pub rule: &'static Rule,
    pub weight: Weight,
    pub is_second_reading: bool,
}

pub struct Owners<'rules> {
    rules: &'rules [&'static Rule],
    linter: Linter,
    limit_codes: Option<Vec<String>>,
}

fn needs_more_than_this_file(linter: Linter, code: &str) -> bool {
    let left_out = match linter {
        Linter::Oxlint => [HALF_WRITTEN_SCRIPT, OFTEN_MEANT_SCRIPT],
        Linter::Ruff => [HALF_WRITTEN_PYTHON, OFTEN_MEANT_PYTHON],
        Linter::PythonScopes | Linter::ShellCheck => return false,
    };
    left_out.iter().any(|codes| codes.contains(&code))
}

fn names_ruff(project_file: &Path) -> bool {
    std::fs::read_to_string(project_file).is_ok_and(|project| project.lines().any(|line| line.starts_with(RUFF_TABLE)))
}

fn repository_has_its_own_rules(linter: Linter, file_path: &str) -> bool {
    let Some(top) = Path::new(file_path).ancestors().skip(1).find(|folder| folder.join(".git").exists()) else {
        return false;
    };
    let has_any = |names: &[&str]| names.iter().any(|name| top.join(name).exists());
    match linter {
        Linter::Oxlint => has_any(&BIOME_CONFIG_NAMES),
        Linter::Ruff => has_any(&RUFF_CONFIG_NAMES) || names_ruff(&top.join("pyproject.toml")),
        Linter::PythonScopes | Linter::ShellCheck => false,
    }
}

fn linted_checks_of(rule: &'static Rule, linter: Linter) -> impl Iterator<Item = &'static Linted> {
    let linted = rule.checks.iter().filter_map(|check| if let Check::Linter(linted) = check { Some(linted) } else { None });
    linted.filter(move |known| known.linter == linter)
}

impl<'rules> Owners<'rules> {
    pub fn of_every_code(rules: &'rules [&'static Rule], linter: Linter) -> Self {
        Self { rules, linter, limit_codes: None }
    }

    pub fn for_file(rules: &'rules [&'static Rule], linter: Linter, file_path: &str) -> Self {
        let limit_codes = repository_has_its_own_rules(linter, file_path).then(|| limit_codes_of(linter));
        Self { limit_codes, ..Self::of_every_code(rules, linter) }
    }

    fn may_be_judged(&self, code: &str) -> bool {
        let is_a_limit = self.limit_codes.as_ref().is_none_or(|limit_codes| limit_codes.iter().any(|limit_code| code.starts_with(limit_code)));
        is_a_limit && !needs_more_than_this_file(self.linter, code)
    }

    pub fn owner_of(&self, code: &str, line: &str, kinds: &FileKinds) -> Option<Owner> {
        if !self.may_be_judged(code) {
            return None;
        }
        let checks = || self.rules.iter().flat_map(|rule| linted_checks_of(rule, self.linter).map(move |linted| (*rule, linted)));
        let named_length = |linted: &Linted| linted.codes.iter().filter(|named| code.starts_with(**named)).map(|named| named.len()).max();
        let closest = checks().filter_map(|(_, linted)| named_length(linted)).max()?;
        let (rule, owning) = checks().find(|(_, linted)| named_length(linted) == Some(closest) && (linted.counts_line)(line))?;
        let is_skipped = kinds.include_any_of(rule.skipped_files) || kinds.include_any_of(owning.skipped_files);
        (!is_skipped).then_some(Owner { rule, weight: owning.weight, is_second_reading: owning.is_second_reading })
    }
}

pub fn codes_no_linter_reports(rule: &'static Rule) -> Vec<String> {
    let mut failures = Vec::new();
    for linter in Linter::ALL {
        let turned_on = [limit_codes_of(linter), general_codes_of(linter)].concat();
        let is_reported = |named: &str| turned_on.iter().any(|code| code.starts_with(named) || named.starts_with(code.as_str()));
        let unknown = linted_checks_of(rule, linter).flat_map(|linted| linted.codes).filter(|named| !named.is_empty() && !is_reported(named));
        failures.extend(unknown.map(|named| format!("{} names {named}, which the rule data does not turn on in {}", rule.id, linter.name())));
    }
    failures
}
