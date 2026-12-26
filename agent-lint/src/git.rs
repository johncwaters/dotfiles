use crate::memory::uncapped;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const SAFE_SETTINGS: [&str; 8] = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "hook.post-index-change.enabled=false", "-c", "safe.bareRepository=explicit"];
const HOOK_ENVIRONMENT_NAMES: [&str; 12] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
    "GIT_SUPER_PREFIX",
    "GIT_NAMESPACE",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_REPLACE_REF_BASE",
];

fn git_command(folder: &Path, git_arguments: &[&str]) -> Command {
    let mut command = Command::new("git");
    for name in HOOK_ENVIRONMENT_NAMES {
        command.env_remove(name);
    }
    command.current_dir(folder).env("GIT_NO_LAZY_FETCH", "1").env("GIT_NO_REPLACE_OBJECTS", "1").args(SAFE_SETTINGS).args(git_arguments);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn started(command: &mut Command) -> Result<Child, String> {
    uncapped(|| command.spawn()).map_err(|failure| format!("git did not start: {failure}"))
}

pub fn started_git(folder: &Path, git_arguments: &[&str]) -> Result<Child, String> {
    started(&mut git_command(folder, git_arguments))
}

fn answer_to(command: &mut Command, git_arguments: &[&str]) -> Result<String, String> {
    let name = git_arguments.first().copied().unwrap_or_default();
    let finished = started(command)?.wait_with_output().map_err(|failure| format!("git {name} was lost: {failure}"))?;
    if !finished.status.success() {
        return Err(format!("git {name} failed: {}", String::from_utf8_lossy(&finished.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&finished.stdout).into_owned())
}

pub fn git_answer(folder: &Path, git_arguments: &[&str]) -> Result<String, String> {
    answer_to(&mut git_command(folder, git_arguments), git_arguments)
}

pub fn git_answer_with_index(folder: &Path, index_file: &Path, git_arguments: &[&str]) -> Result<String, String> {
    answer_to(git_command(folder, git_arguments).env("GIT_INDEX_FILE", index_file).env("GIT_LFS_SKIP_SMUDGE", "1"), git_arguments)
}

pub fn listed_paths(output: &str) -> Vec<String> {
    output.split_terminator('\0').map(str::to_owned).collect()
}
