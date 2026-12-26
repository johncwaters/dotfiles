use super::rule_data::RuleData;
use super::{Linted, Linter, Weight};
use crate::file_kind::FileKinds;
use crate::judge::MAX_JUDGED_BYTES;
use crate::rule::{Check, Rule, Stage};
use crate::text::{plain_text, read_regular_file};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const OFTEN_MEANT: [&str; 4] = ["eslint(no-control-regex)", "typescript(triple-slash-reference)", "B008", "F704"];
const BIOME_CONFIG_NAMES: [&str; 4] = ["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];
const RUFF_CONFIG_NAMES: [&str; 2] = ["ruff.toml", ".ruff.toml"];
const PYTHON_PROJECT_NAME: &str = "pyproject.toml";
const PYTHON_ENV_NAME: &str = "pyvenv.cfg";
const RUFF_TABLE: &str = "[tool.ruff";
const TYPE_RULES_NAME: &str = "ty.toml";
const MAX_EXTENDED_CONFIGS: usize = 32;
const CRASH_MARKERS: [&str; 14] = [
    "killed by signal",
    "panicked at",
    "internal panic",
    "thread '",
    "stack backtrace:",
    "rust_backtrace",
    "segmentation fault",
    "sigsegv",
    "sigabrt",
    "sigkill",
    "fatal internal",
    "stack overflow",
    "internal error",
    "its answer is ",
];
const BIOME_CONFIG_CLUES: [&str; 9] = ["parse", "deserialize", "configuration", "extends", "invalid", "schema", "unknown key", "version", "expected"];
const RUFF_CONFIG_CLUES: [&str; 7] = ["failed to load", "failed to parse", "toml parse error", "unknown field", "required-version", "invalid", "circular configuration"];
const TY_CONFIG_CLUES: [&str; 6] = ["is not a valid", "failed to load", "failed to parse", "toml parse error", "unknown field", "invalid"];
const TY_ENVIRONMENT_CLUES: [&str; 6] = ["pyvenv.cfg", "site-packages", "failed to discover", "python installation", "virtual environment", "does not point to a directory"];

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

pub fn quoted_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut index = start + 1;
    while index < bytes.len() {
        if quote == b'"' && bytes[index] == b'\\' {
            index = (index + 2).min(bytes.len());
            continue;
        }
        if bytes[index] == quote {
            return index + 1;
        }
        index += 1;
    }
    bytes.len()
}

pub fn without_jsonc_comments(text: &str) -> String {
    let normalized = plain_text(text);
    let bytes = normalized.as_bytes();
    let mut cleaned = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let end = quoted_end(bytes, index, b'"');
            cleaned.extend_from_slice(&bytes[index..end]);
            index = end;
            continue;
        }
        if bytes[index..].starts_with(b"//") {
            index = bytes[index..].iter().position(|entry| *entry == b'\n').map_or(bytes.len(), |offset| index + offset);
            continue;
        }
        if bytes[index..].starts_with(b"/*") {
            index = bytes[index + 2..].windows(2).position(|pair| pair == b"*/").map_or(bytes.len(), |offset| index + 2 + offset + 2);
            continue;
        }
        cleaned.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(cleaned).unwrap_or_default()
}

fn without_trailing_commas(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut cleaned = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let end = quoted_end(bytes, index, b'"');
            cleaned.extend_from_slice(&bytes[index..end]);
            index = end;
            continue;
        }
        if bytes[index] == b',' && matches!(bytes[index + 1..].iter().find(|byte| !byte.is_ascii_whitespace()), Some(b']' | b'}')) {
            index += 1;
            continue;
        }
        cleaned.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(cleaned).unwrap_or_default()
}

pub fn parse_jsonc(path: &Path) -> Option<Value> {
    let text = read_regular_file(path, MAX_JUDGED_BYTES)?;
    serde_json::from_str(&without_trailing_commas(&without_jsonc_comments(&text))).ok()
}

pub fn extended_biome_values(config: &Value) -> Vec<String> {
    let entries: Vec<&str> = match config.get("extends") {
        Some(Value::String(one)) => vec![one.as_str()],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    entries.into_iter().filter(|entry| *entry != "//").map(str::to_owned).collect()
}

fn has_biome_linter_rules(top: &Path) -> bool {
    let Ok(canonical_top) = top.canonicalize() else {
        return false;
    };
    let Some(first) = BIOME_CONFIG_NAMES.iter().map(|name| top.join(name)).find(|candidate| candidate.is_file()) else {
        return false;
    };
    let mut pending = vec![first];
    let mut visited = HashSet::new();
    while let Some(config_path) = pending.pop() {
        if visited.len() >= MAX_EXTENDED_CONFIGS {
            break;
        }
        let Ok(canonical) = config_path.canonicalize() else {
            continue;
        };
        if !canonical.starts_with(&canonical_top) || !visited.insert(canonical) {
            continue;
        }
        let Some(config) = parse_jsonc(&config_path) else {
            return true;
        };
        if let Some(enabled) = config.pointer("/linter/enabled").and_then(Value::as_bool) {
            return enabled;
        }
        let folder = config_path.parent().unwrap_or(Path::new(""));
        pending.extend(extended_biome_values(&config).into_iter().filter(|entry| !Path::new(entry).is_absolute()).map(|entry| folder.join(entry)));
    }
    true
}

fn names_ruff(project_file: &Path) -> bool {
    read_regular_file(project_file, MAX_JUDGED_BYTES).is_some_and(|project| plain_text(&project).lines().any(|line| line.starts_with(RUFF_TABLE)))
}

pub fn is_a_linter_config(file_name: &str) -> bool {
    BIOME_CONFIG_NAMES.contains(&file_name) || RUFF_CONFIG_NAMES.contains(&file_name) || [PYTHON_PROJECT_NAME, TYPE_RULES_NAME, PYTHON_ENV_NAME].contains(&file_name)
}

pub fn has_its_own_rules(linter: Linter, top: &Path) -> bool {
    let has_any = |names: &[&str]| names.iter().any(|name| top.join(name).is_file());
    match linter {
        Linter::Oxlint | Linter::Biome => has_biome_linter_rules(top),
        Linter::Ruff | Linter::RepositoryRuff => has_any(&RUFF_CONFIG_NAMES) || names_ruff(&top.join(PYTHON_PROJECT_NAME)),
        _ => false,
    }
}

pub fn config_folder_for(linter: Linter, root: &Path, file_path: &str) -> Option<PathBuf> {
    let full = root.join(file_path);
    let start = full.parent().unwrap_or(root);
    start.ancestors().take_while(|folder| folder.starts_with(root)).find(|folder| has_its_own_rules(linter, folder)).map(Path::to_owned)
}

pub fn repository_of(file_path: &Path) -> Option<&Path> {
    file_path.ancestors().skip(1).find(|folder| folder.join(".git").exists())
}

pub fn is_ty_environment_error(complaint: &str) -> bool {
    let lowered = complaint.to_ascii_lowercase();
    !CRASH_MARKERS.iter().any(|marker| lowered.contains(marker)) && TY_ENVIRONMENT_CLUES.iter().any(|clue| lowered.contains(clue))
}

pub fn blames_the_repositorys_config(linter: Linter, complaint: &str) -> bool {
    let lowered = complaint.to_ascii_lowercase();
    if CRASH_MARKERS.iter().any(|marker| lowered.contains(marker)) {
        return false;
    }
    if linter == Linter::Ty && TY_ENVIRONMENT_CLUES.iter().any(|clue| lowered.contains(clue)) {
        return true;
    }
    let (config_names, clues): (&[&str], &[&str]) = match linter {
        Linter::Biome => (&BIOME_CONFIG_NAMES, &BIOME_CONFIG_CLUES),
        Linter::RepositoryRuff => (&[RUFF_CONFIG_NAMES[0], PYTHON_PROJECT_NAME], &RUFF_CONFIG_CLUES),
        Linter::Ty => (&[TYPE_RULES_NAME, PYTHON_PROJECT_NAME], &TY_CONFIG_CLUES),
        _ => (&[], &[]),
    };
    config_names.iter().any(|name| lowered.contains(name)) && clues.iter().any(|clue| lowered.contains(clue))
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
        let target = Path::new(file_path);
        let is_judged_by_its_own_rules =
            repository_of(target).is_some_and(|top| target.parent().unwrap_or(top).ancestors().take_while(|folder| folder.starts_with(top)).any(|folder| has_its_own_rules(linter, folder)));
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
        let ignored = if linter == Linter::Ruff { rule_data.ruff.ignored_codes.as_slice() } else { &[] };
        let is_ignored = |named: &str| ignored.iter().any(|code| named == code || named.starts_with(code.as_str()));
        let is_reported = |named: &str| !is_ignored(named) && turned_on.iter().any(|code| code.starts_with(named) || named.starts_with(code.as_str()));
        let unknown = linted_checks_of(rule, linter).flat_map(|linted| linted.codes).filter(|named| !named.is_empty() && !is_reported(named));
        failures.extend(unknown.map(|named| format!("{} names {named}, which the rule data does not turn on in {}", rule.id, linter.name())));
    }
    failures
}
