use super::Linter;
use super::programs::{biome_program, cargo_program, oxlint_script, program, program_without_a_shim, python, type_checker_script};
use super::rule_data::{OXLINT_DEFAULTS_CONFIG_NAME, RuffRules, RuleData};
use super::workspace::Workspace;
use std::path::{Path, PathBuf};
use std::process::Command;

const PYTHON_SCOPES: &str = include_str!("../../tools/python-scopes.py");
const TYPE_CHECKER_MEMORY: &str = "1GiB";
const SHELL_CODES_NEEDING_OTHER_FILES: &str = "SC1090,SC1091,SC2034,SC2148,SC2153,SC2154,SC2317,SC2329";
const SHELL_CODES_GUESSING_INTENT: &str = "SC1007,SC2016,SC2088";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    OneFile,
    WithTypes,
}

pub fn oxlint(config: &Path, depth: Depth) -> Option<Command> {
    let node = program("node")?;
    let mut command = Command::new(&node);
    command.arg(oxlint_script(&node)?);
    if depth == Depth::WithTypes {
        command.env("OXLINT_TSGOLINT_PATH", type_checker_script(&node)?).env("GOMEMLIMIT", TYPE_CHECKER_MEMORY).args(["--type-aware", "--type-check"]);
    }
    command.arg("-c").arg(config).args(["--disable-nested-config", "--no-error-on-unmatched-pattern", "-f", "json", "--"]);
    Some(command)
}

pub fn biome() -> Option<Command> {
    let (biome, script) = biome_program()?;
    let mut command = Command::new(biome);
    command.env_remove("BIOME_CONFIG_PATH").args(script).args(["lint", "--reporter=json", "--max-diagnostics=none", "--no-errors-on-unmatched", "--vcs-use-ignore-file=false", "--"]);
    Some(command)
}

fn module_run_away_from_the_working_folder(module: &str) -> String {
    format!("import sys; sys.path = [entry for entry in sys.path if entry]; import runpy; runpy.run_module('{module}', run_name='__main__')")
}

fn python_tool(tool: &str) -> Option<(PathBuf, Vec<String>)> {
    let as_a_module = || Some((python()?, vec!["-c".to_owned(), module_run_away_from_the_working_folder(tool)]));
    program_without_a_shim(tool).map(|installed| (installed, Vec::new())).or_else(as_a_module)
}

fn ruff_check() -> Option<Command> {
    let (ruff, opening) = python_tool("ruff")?;
    let mut command = Command::new(ruff);
    command.env_remove("RUFF_OUTPUT_FILE").env_remove("RUFF_CONFIG").args(opening).args(["check", "--no-cache", "--output-format=json"]);
    Some(command)
}

pub fn ruff(rules: &RuffRules, codes: &[String]) -> Option<Command> {
    let mut command = ruff_check()?;
    command.args(["--isolated", "--preview", "--select", &codes.join(",")]);
    if !rules.ignored_codes.is_empty() {
        command.args(["--ignore", &rules.ignored_codes.join(",")]);
    }
    command.args(rules.settings.iter().flat_map(|setting| ["--config", setting])).arg("--");
    Some(command)
}

pub fn repository_ruff(isolated_config_home: &Path) -> Option<Command> {
    let mut command = ruff_check()?;
    command.env("XDG_CONFIG_HOME", isolated_config_home).args(["--force-exclude", "--"]);
    Some(command)
}

pub fn ty(isolated_config_home: &Path, has_own_config: bool, fallback_python: Option<&Path>) -> Option<Command> {
    let (ty, opening) = python_tool("ty")?;
    let mut command = Command::new(ty);
    command.env_remove("TY_CONFIG_FILE").env_remove("VIRTUAL_ENV").env_remove("CONDA_PREFIX").env("XDG_CONFIG_HOME", isolated_config_home).args(opening).arg("check");
    if !has_own_config {
        command.args(["--config-file", "/dev/null"]);
    }
    if let Some(python_path) = fallback_python {
        command.arg("--python").arg(python_path);
    }
    command.args(["--ignore", "import-not-found", "--output-format=gitlab", "--"]);
    Some(command)
}

pub fn python_scopes() -> Option<Command> {
    let mut command = Command::new(python()?);
    command.args(["-I", "-c", PYTHON_SCOPES]);
    Some(command)
}

pub fn shellcheck() -> Option<Command> {
    let mut command = Command::new(program("shellcheck")?);
    command.env("SHELLCHECK_OPTS", "").args(["--norc", "--severity=info", "--format=json1"]);
    command.arg(format!("--exclude={SHELL_CODES_NEEDING_OTHER_FILES},{SHELL_CODES_GUESSING_INTENT}")).arg("--");
    Some(command)
}

pub fn command_at_a_write(linter: Linter, workspace: &Workspace) -> Option<Command> {
    let rule_data = RuleData::built_in();
    let mut command = match linter {
        Linter::Oxlint => {
            rule_data.write_configs_to(workspace.folder()).ok()?;
            oxlint(Path::new(OXLINT_DEFAULTS_CONFIG_NAME), Depth::OneFile)
        }
        Linter::Ruff => ruff(&rule_data.ruff, &rule_data.ruff.every_code()),
        Linter::PythonScopes => python_scopes(),
        Linter::ShellCheck => shellcheck(),
        Linter::Biome | Linter::RepositoryRuff | Linter::Ty | Linter::Clippy | Linter::ImportCircles => None,
    }?;
    command.current_dir(workspace.folder());
    Some(command)
}

pub fn missing_linters() -> Vec<&'static str> {
    let is_installed = |linter: &Linter| match linter {
        Linter::Oxlint => oxlint(Path::new(""), Depth::WithTypes).is_some(),
        Linter::Biome => biome_program().is_some(),
        Linter::Ruff | Linter::RepositoryRuff => python_tool("ruff").is_some(),
        Linter::Ty => python_tool("ty").is_some(),
        Linter::PythonScopes => python().is_some(),
        Linter::ShellCheck => program("shellcheck").is_some(),
        Linter::Clippy => cargo_program().is_some(),
        Linter::ImportCircles => true,
    };
    Linter::ALL.into_iter().filter(|linter| !is_installed(linter)).map(Linter::name).collect()
}
