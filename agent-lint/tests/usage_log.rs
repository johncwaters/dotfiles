use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn fresh_state_dir(label: &str) -> PathBuf {
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("agent-lint-usage-{label}-{}-{sequence}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("temp state dir is created");
    dir
}

fn run_hook(state_home: &Path, stage: &str, agent: &str, payload: &[u8]) -> Output {
    let mut child = Command::new(program())
        .args(["hook", stage, &format!("--agent={agent}")])
        .env("XDG_STATE_HOME", state_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("agent-lint starts");
    child.stdin.take().expect("stdin is piped").write_all(payload).expect("payload is written");
    child.wait_with_output().expect("agent-lint exits")
}

fn read_rows(state_home: &Path) -> Vec<Vec<String>> {
    let content = std::fs::read_to_string(state_home.join("agent-lint/usage.tsv")).expect("usage.tsv exists");
    content.lines().map(|line| line.split('\t').map(ToOwned::to_owned).collect()).collect()
}

#[test]
fn pre_edit_allow_and_refusal_append_structured_usage_rows() {
    let state = fresh_state_dir("pre-edit");
    let clean = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "clean.ts", "content": "export const answer = 42;\n" }
    })
    .to_string();
    let allow_out = run_hook(&state, "pre-edit", "claude", clean.as_bytes());
    assert!(allow_out.status.success());
    assert!(allow_out.stdout.is_empty());
    assert!(allow_out.stderr.is_empty());

    let bad = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "deck.ts", "content": "export function choose(isReady: boolean) {\n  if (isReady) { return 1; } else { return 2; }\n}\n" }
    })
    .to_string();
    let deny_out = run_hook(&state, "pre-edit", "claude", bad.as_bytes());
    assert!(deny_out.status.success());
    assert!(deny_out.stderr.is_empty());
    assert!(!deny_out.stdout.is_empty());

    let rows = read_rows(&state);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].len(), 8);
    assert!(rows[0][0].ends_with('Z') && rows[0][0].len() == 20, "timestamp: {}", rows[0][0]);
    assert_eq!(rows[0][2], "pre-edit");
    assert_eq!(rows[0][3], "claude");
    assert_eq!(rows[0][4], "allow");
    assert!(rows[0][5].parse::<u64>().is_ok());
    assert_eq!(rows[0][6], "-");
    assert_eq!(rows[0][7], "-");

    assert_eq!(rows[1][2], "pre-edit");
    assert_eq!(rows[1][3], "claude");
    assert_eq!(rows[1][4], "refuse");
    assert_eq!(rows[1][6], "no-else");

    std::fs::remove_dir_all(&state).ok();
}

#[test]
fn hook_error_outcomes_stay_silent_and_record_reason() {
    let state = fresh_state_dir("hook-errors");

    let bad_agent = run_hook(&state, "pre-edit", "unknown", b"{}");
    assert!(bad_agent.status.success() && bad_agent.stdout.is_empty() && bad_agent.stderr.is_empty());

    let bad_json = run_hook(&state, "post-edit", "agy", b"{not json");
    assert!(bad_json.status.success() && bad_json.stdout.is_empty() && bad_json.stderr.is_empty());

    let huge = vec![b'a'; 8 * 1024 * 1024 + 16];
    let oversized = run_hook(&state, "pre-edit", "codex", &huge);
    assert!(oversized.status.success() && oversized.stdout.is_empty() && oversized.stderr.is_empty());

    let rows = read_rows(&state);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0][4], "invalid_agent");
    assert_eq!(rows[1][2], "post-edit");
    assert_eq!(rows[1][3], "agy");
    assert_eq!(rows[1][4], "bad_payload");
    assert_ne!(rows[1][7], "-");
    assert_eq!(rows[2][3], "codex");
    assert_eq!(rows[2][4], "oversized_payload");

    std::fs::remove_dir_all(&state).ok();
}

#[test]
fn check_rules_and_commit_errors_are_logged_while_probes_are_not() {
    let state = fresh_state_dir("commands");

    for probe in [vec!["version"], vec!["rules", "--json"], vec!["tools", "--json"]] {
        let out = Command::new(program()).args(&probe).env("XDG_STATE_HOME", &state).output().expect("probe runs");
        assert!(out.status.success());
    }
    assert!(!state.join("agent-lint/usage.tsv").exists(), "probe commands must not write usage.tsv");

    let missing = Command::new(program()).args(["check-rules", "/nonexistent/agent-lint-rules-dir"]).env("XDG_STATE_HOME", &state).output().expect("check-rules runs");
    assert!(!missing.status.success());

    let bad_commit = Command::new(program()).args(["commit", "--base", "0000000", "--head", "0000000", "--json"]).env("XDG_STATE_HOME", &state).output().expect("commit runs");
    assert!(!bad_commit.status.success());

    let rows = read_rows(&state);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][2], "check-rules");
    assert_eq!(rows[0][4], "error");
    assert_eq!(rows[1][2], "commit");
    assert_eq!(rows[1][4], "error");

    std::fs::remove_dir_all(&state).ok();
}

#[test]
fn usage_log_rotates_above_5_mib_and_ignores_unwritable_state_dir() {
    let state = fresh_state_dir("rotate");
    let log_dir = state.join("agent-lint");
    std::fs::create_dir_all(&log_dir).expect("log dir created");
    let log_path = log_dir.join("usage.tsv");
    std::fs::write(&log_path, vec![b'x'; 5 * 1024 * 1024 + 10]).expect("seed oversized log");

    let clean = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "clean.ts", "content": "export const answer = 1;\n" }
    })
    .to_string();
    let out = run_hook(&state, "pre-edit", "claude", clean.as_bytes());
    assert!(out.status.success() && out.stderr.is_empty());

    assert!(log_dir.join("usage.tsv.1").exists(), "rotated log should exist");
    let rows = read_rows(&state);
    assert_eq!(rows.len(), 1, "fresh usage.tsv should hold only the new row");

    let blocker = state.join("not-a-directory");
    std::fs::write(&blocker, b"file").expect("blocker file created");
    let unwritable = run_hook(&blocker, "pre-edit", "claude", clean.as_bytes());
    assert!(unwritable.status.success() && unwritable.stdout.is_empty() && unwritable.stderr.is_empty());

    std::fs::remove_dir_all(&state).ok();
}

#[test]
fn agy_clean_post_edit_logs_allow_and_relative_state_home_does_not_write_in_cwd() {
    let state = fresh_state_dir("agy-post-edit");
    let agy_clean = json!({
        "cwd": state.to_string_lossy(),
        "result": "ok",
        "toolCall": { "name": "write_file", "args": { "Path": "clean.ts" } }
    })
    .to_string();
    let post_out = run_hook(&state, "post-edit", "agy", agy_clean.as_bytes());
    assert!(post_out.status.success() && post_out.stderr.is_empty());
    let rows = read_rows(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][2], "post-edit");
    assert_eq!(rows[0][3], "agy");
    assert_eq!(rows[0][4], "allow");
    assert_eq!(rows[0][6], "-");

    let sandbox_cwd = fresh_state_dir("relative-cwd");
    let mut child = Command::new(program())
        .args(["hook", "pre-edit", "--agent=claude"])
        .current_dir(&sandbox_cwd)
        .env("XDG_STATE_HOME", "relative-state")
        .env("HOME", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("agent-lint starts");
    child.stdin.take().expect("stdin is piped").write_all(b"{}").expect("payload written");
    let rel_out = child.wait_with_output().expect("agent-lint exits");
    assert!(rel_out.status.success() && rel_out.stdout.is_empty() && rel_out.stderr.is_empty());
    assert!(!sandbox_cwd.join("relative-state").exists(), "relative XDG_STATE_HOME must be ignored");
    assert!(!sandbox_cwd.join(".local").exists(), "empty HOME must be ignored");

    std::fs::remove_dir_all(&state).ok();
    std::fs::remove_dir_all(&sandbox_cwd).ok();
}
