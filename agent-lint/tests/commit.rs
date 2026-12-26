use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BRANCH: &str = "if (ready) { start(); } else { stop(); }\n";

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn git(repository: &Path, git_arguments: &[&str]) -> String {
    let output = Command::new("git").current_dir(repository).args(git_arguments).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn empty_repository(name: &str) -> PathBuf {
    let repository = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "--quiet"]);
    repository
}

fn tree_of(repository: &Path, files: &[(&str, &str)]) -> String {
    git(repository, &["read-tree", "--empty"]);
    for (file_path, content) in files {
        std::fs::write(repository.join(file_path), content).unwrap();
        git(repository, &["add", "--", file_path]);
    }
    git(repository, &["write-tree"])
}

fn judged(repository: &Path, base_tree: &str, head_tree: &str) -> Output {
    Command::new(program()).current_dir(repository).args(["commit", "--base", base_tree, "--head", head_tree, "--json"]).output().unwrap()
}

#[test]
fn a_commit_that_adds_an_else_is_refused_and_one_that_moves_it_to_another_file_is_not() {
    let repository = empty_repository("moved");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("old.ts", BRANCH)]);
    let grown_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("old.ts", BRANCH)]);
    let moved_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("old.ts", "start();\n")]);
    let refused = judged(&repository, &base_tree, &grown_tree);
    assert_eq!(refused.status.code(), Some(1));
    let verdict: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(verdict["refusals"][0]["files"], serde_json::json!(["deck.ts"]));
    assert!(verdict["refusals"][0]["text"].as_str().unwrap().starts_with("ERROR: no-else refused this commit for deck.ts.\nWhy: it adds 1 else branch;"));
    let passed = judged(&repository, &base_tree, &moved_tree);
    assert_eq!(passed.status.code(), Some(0));
    assert_eq!(serde_json::from_slice::<Value>(&passed.stdout).unwrap()["refusals"], serde_json::json!([]));
}

#[test]
fn a_comment_moved_to_another_file_passes_and_one_put_in_the_place_of_another_is_refused() {
    let repository = empty_repository("comments");
    let base_tree = tree_of(&repository, &[("deck.ts", "// the port opens late\nstart();\n"), ("table.ts", "stop();\n")]);
    let moved_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("table.ts", "stop(); // the port opens late\n")]);
    let swapped_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("table.ts", "// the table closes early\nstop();\n")]);
    assert_eq!(judged(&repository, &base_tree, &moved_tree).status.code(), Some(0));
    let verdict: Value = serde_json::from_slice(&judged(&repository, &base_tree, &swapped_tree).stdout).unwrap();
    assert_eq!(verdict["refusals"][0]["files"], serde_json::json!(["table.ts"]));
    assert_eq!(verdict["refusals"][0]["lines"], serde_json::json!(["// the table closes early"]));
}

#[test]
fn a_file_that_costs_too_much_to_read_stops_the_commit_that_adds_it_and_not_the_one_that_mends_it() {
    let repository = empty_repository("costly");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n")]);
    let tangled = "a<".repeat(500_000);
    let unending = format!("\"\"\"{}", "\\a".repeat(500_000));
    let head_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("tangled.ts", &tangled), ("unending.kt", &unending)]);
    let stopped = judged(&repository, &base_tree, &head_tree);
    assert_eq!(stopped.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&stopped.stderr).trim(), "ERROR: agent-lint could not judge this commit: tangled.ts: it cannot be parsed: it is broken, or takes too much time or memory");
    let mended_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("tangled.ts", "start();\n"), ("unending.kt", &unending)]);
    let refused = judged(&repository, &head_tree, &mended_tree);
    assert_eq!(refused.status.code(), Some(0), "{}", String::from_utf8_lossy(&refused.stderr));
    let verdict: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(verdict["unjudged"], serde_json::json!(["tangled.ts: its earlier version cannot be parsed, so nothing shows what this change adds"]));
}

#[test]
fn a_commit_that_cannot_be_read_is_an_error_and_never_a_pass() {
    let repository = empty_repository("unreadable");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n")]);
    let unreadable = judged(&repository, &base_tree, "0123456789012345678901234567890123456789");
    assert_eq!(unreadable.status.code(), Some(2));
    assert!(unreadable.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unreadable.stderr).starts_with("ERROR: agent-lint could not judge this commit"));
}
