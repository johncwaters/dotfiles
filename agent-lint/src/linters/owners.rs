use super::rule_data::RuleData;
use super::{Linted, Linter, Weight};
use crate::file_kind::FileKinds;
use crate::rule::{Check, Rule, Stage};
use std::path::Path;

const OFTEN_MEANT: [&str; 4] = ["eslint(no-control-regex)", "typescript(triple-slash-reference)", "B008", "F704"];
const BIOME_CONFIG_NAMES: [&str; 4] = ["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];
const RUFF_CONFIG_NAMES: [&str; 2] = ["ruff.toml", ".ruff.toml"];
const PYTHON_PROJECT_NAME: &str = "pyproject.toml";
const RUFF_TABLE: &str = "[tool.ruff";
const TYPE_RULES_NAME: &str = "ty.toml";

pub struct Owner {
    pub rule: &'static Rule,
    pub weight: Weight,
    pub is_second_reading: bool,
}

pub struct Owners<'rules> {
    rules: &'rules [&'static Rule],
    linter: Linter,
    stage: Stage,
    limit_codes: Option<Vec<String>>,
}

fn names_ruff(project_file: &Path) -> bool {
    std::fs::read_to_string(project_file).is_ok_and(|project| project.lines().any(|line| line.starts_with(RUFF_TABLE)))
}

pub fn is_a_linter_config(file_name: &str) -> bool {
    BIOME_CONFIG_NAMES.contains(&file_name) || RUFF_CONFIG_NAMES.contains(&file_name) || [PYTHON_PROJECT_NAME, TYPE_RULES_NAME].contains(&file_name)
}

pub fn has_its_own_rules(linter: Linter, top: &Path) -> bool {
    let has_any = |names: &[&str]| names.iter().any(|name| top.join(name).exists());
    match linter {
        Linter::Oxlint | Linter::Biome => has_any(&BIOME_CONFIG_NAMES),
        Linter::Ruff | Linter::RepositoryRuff => has_any(&RUFF_CONFIG_NAMES) || names_ruff(&top.join(PYTHON_PROJECT_NAME)),
        _ => false,
    }
}

pub fn repository_of(file_path: &Path) -> Option<&Path> {
    file_path.ancestors().skip(1).find(|folder| folder.join(".git").exists())
}

pub fn blames_the_repositorys_config(linter: Linter, complaint: &str) -> bool {
    let config_names: &[&str] = match linter {
        Linter::Biome => &BIOME_CONFIG_NAMES,
        Linter::RepositoryRuff => &[RUFF_CONFIG_NAMES[0], PYTHON_PROJECT_NAME],
        Linter::Ty => &[TYPE_RULES_NAME, PYTHON_PROJECT_NAME],
        _ => &[],
    };
    config_names.iter().any(|name| complaint.contains(name))
}

fn linted_checks_of(rule: &'static Rule, linter: Linter) -> impl Iterator<Item = &'static Linted> {
    let linted = rule.checks.iter().filter_map(|check| if let Check::Linter(linted) = check { Some(linted) } else { None });
    linted.filter(move |known| known.linter == linter)
}

impl<'rules> Owners<'rules> {
    pub fn at(stage: Stage, rules: &'rules [&'static Rule], linter: Linter) -> Self {
        Self { rules, linter, stage, limit_codes: None }
    }

    pub fn at_a_write_of(file_path: &str, rules: &'rules [&'static Rule], linter: Linter) -> Self {
        let is_judged_by_its_own_rules = repository_of(Path::new(file_path)).is_some_and(|top| has_its_own_rules(linter, top));
        let limit_codes = is_judged_by_its_own_rules.then(|| RuleData::built_in().limit_codes_of(linter));
        Self { limit_codes, ..Self::at(Stage::Write, rules, linter) }
    }

    fn may_be_judged(&self, code: &str) -> bool {
        let is_a_limit = self.limit_codes.as_ref().is_none_or(|limit_codes| limit_codes.iter().any(|limit_code| code.starts_with(limit_code)));
        is_a_limit && (self.stage == Stage::Commit || !OFTEN_MEANT.contains(&code))
    }

    pub fn owner_of(&self, code: &str, line: &str, kinds: &FileKinds) -> Option<Owner> {
        if !self.may_be_judged(code) {
            return None;
        }
        let checks = || self.rules.iter().flat_map(|rule| linted_checks_of(rule, self.linter).map(move |linted| (*rule, linted)));
        let named_length = |linted: &Linted| linted.codes.iter().filter(|named| code.starts_with(**named)).map(|named| named.len()).max();
        let closest = checks().filter_map(|(_, linted)| named_length(linted)).max()?;
        let (rule, owning) = checks().find(|(_, linted)| named_length(linted) == Some(closest) && (linted.counts_line)(line))?;
        let is_judged_now = self.stage == Stage::Commit || owning.stage == self.stage;
        let is_skipped = kinds.include_any_of(rule.skipped_files) || kinds.include_any_of(owning.skipped_files);
        (is_judged_now && !is_skipped).then_some(Owner { rule, weight: owning.weight, is_second_reading: owning.is_second_reading })
    }
}

pub fn codes_no_linter_reports(rule: &'static Rule) -> Vec<String> {
    let rule_data = RuleData::built_in();
    let mut failures = Vec::new();
    for linter in Linter::ALL {
        let turned_on = [rule_data.limit_codes_of(linter), rule_data.general_codes_of(linter)].concat();
        let is_reported = |named: &str| turned_on.iter().any(|code| code.starts_with(named) || named.starts_with(code.as_str()));
        let unknown = linted_checks_of(rule, linter).flat_map(|linted| linted.codes).filter(|named| !named.is_empty() && !is_reported(named));
        failures.extend(unknown.map(|named| format!("{} names {named}, which the rule data does not turn on in {}", rule.id, linter.name())));
    }
    failures
}
