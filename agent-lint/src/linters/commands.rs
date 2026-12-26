use super::Linter;
use super::programs::{oxlint_script, program, python};
use super::workspace::Workspace;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const OXLINT_CONFIG: &str = include_str!("../../tools/oxlint.json");
const OXLINT_CATEGORY: &str = "correctness";
const CODES_OF_THAT_CATEGORY_A_RULE_NAMES: [&str; 2] = ["eslint(no-self-assign)", "eslint(no-unused-expressions)"];
const RUFF_RULES: &str = include_str!("../../tools/ruff-rules.json");
const PYTHON_SCOPES: &str = include_str!("../../tools/python-scopes.py");
const OXLINT_CONFIG_NAME: &str = "oxlint-rules.json";
const SHELL_CODES_NEEDING_OTHER_FILES: &str = "SC1090,SC1091,SC2034,SC2148,SC2153,SC2154,SC2317,SC2329";
const SHELL_CODES_GUESSING_INTENT: &str = "SC1007,SC2016,SC2088";

pub struct RuffRules {
    limit_codes: Vec<String>,
    general_codes: Vec<String>,
    settings: Vec<String>,
}

fn names_in(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl RuffRules {
    fn read() -> Self {
        let rules: Value = serde_json::from_str(RUFF_RULES).unwrap_or_default();
        let settings = ["limits", "settings"].into_iter().filter_map(|group| rules[group].as_object()).flatten();
        Self { limit_codes: names_in(&rules["limitRules"]), general_codes: names_in(&rules["generalRules"]), settings: settings.map(|(setting, value)| format!("{setting}={value}")).collect() }
    }
}

fn oxlint_limit_codes() -> Vec<String> {
    let config: Value = serde_json::from_str(OXLINT_CONFIG).unwrap_or_default();
    let names = config["rules"].as_object().into_iter().flatten().map(|(name, _)| name.split_once('/').unwrap_or(("eslint", name)));
    names.map(|(plugin, rule_name)| format!("{plugin}({rule_name})")).collect()
}

pub fn limit_codes_of(linter: Linter) -> Vec<String> {
    match linter {
        Linter::Oxlint => oxlint_limit_codes(),
        Linter::Ruff => RuffRules::read().limit_codes,
        Linter::PythonScopes => vec!["house(".to_owned()],
        Linter::ShellCheck => vec!["SC".to_owned()],
    }
}

pub fn general_codes_of(linter: Linter) -> Vec<String> {
    match linter {
        Linter::Ruff => RuffRules::read().general_codes,
        Linter::Oxlint => CODES_OF_THAT_CATEGORY_A_RULE_NAMES.map(str::to_owned).to_vec(),
        Linter::PythonScopes | Linter::ShellCheck => Vec::new(),
    }
}

fn oxlint(workspace: &Workspace) -> Option<Command> {
    let node = program("node")?;
    let script = oxlint_script(&node)?;
    std::fs::write(workspace.folder().join(OXLINT_CONFIG_NAME), OXLINT_CONFIG).ok()?;
    let mut command = Command::new(node);
    command.arg(script).args(["-D", OXLINT_CATEGORY, "-c", OXLINT_CONFIG_NAME, "--disable-nested-config", "--no-error-on-unmatched-pattern", "-f", "json", "--"]);
    Some(command)
}

fn ruff_program() -> Option<(PathBuf, &'static [&'static str])> {
    program("ruff").map(|ruff| (ruff, &[][..])).or_else(|| Some((python()?, &["-m", "ruff"])))
}

fn ruff() -> Option<Command> {
    let (ruff, opening) = ruff_program()?;
    let RuffRules { limit_codes, general_codes, settings } = RuffRules::read();
    let mut command = Command::new(ruff);
    command.env_remove("RUFF_OUTPUT_FILE").args(opening).args(["check", "--no-cache", "--isolated", "--preview", "--output-format=json", "--select", &[limit_codes, general_codes].concat().join(",")]);
    command.args(settings.iter().flat_map(|setting| ["--config", setting])).arg("--");
    Some(command)
}

fn python_scopes() -> Option<Command> {
    let mut command = Command::new(python()?);
    command.args(["-I", "-c", PYTHON_SCOPES]);
    Some(command)
}

fn shellcheck() -> Option<Command> {
    let mut command = Command::new(program("shellcheck")?);
    command.env("SHELLCHECK_OPTS", "").args(["--norc", "--severity=info", "--format=json1"]);
    command.arg(format!("--exclude={SHELL_CODES_NEEDING_OTHER_FILES},{SHELL_CODES_GUESSING_INTENT}")).arg("--");
    Some(command)
}

pub fn command_for(linter: Linter, workspace: &Workspace) -> Option<Command> {
    let mut command = match linter {
        Linter::Oxlint => oxlint(workspace),
        Linter::Ruff => ruff(),
        Linter::PythonScopes => python_scopes(),
        Linter::ShellCheck => shellcheck(),
    }?;
    command.current_dir(workspace.folder());
    Some(command)
}

pub fn missing_linters() -> Vec<&'static str> {
    let is_installed = |linter: &Linter| match linter {
        Linter::Oxlint => program("node").and_then(|node| oxlint_script(&node)).is_some(),
        Linter::Ruff => ruff_program().is_some(),
        Linter::PythonScopes => python().is_some(),
        Linter::ShellCheck => program("shellcheck").is_some(),
    };
    Linter::ALL.into_iter().filter(|linter| !is_installed(linter)).map(Linter::name).collect()
}
