use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const COMMITTED: &str = "async function load(): Promise<void> {}\nload();\n";

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn git(repository: &Path, git_arguments: &[&str]) {
    assert!(Command::new("git").current_dir(repository).args(git_arguments).status().unwrap().success());
}

fn repository_with_a_lost_promise(name: &str) -> PathBuf {
    let repository = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "--quiet"]);
    std::fs::write(repository.join("tsconfig.json"), r#"{ "compilerOptions": { "strict": true, "module": "nodenext" } }"#).unwrap();
    std::fs::write(repository.join("save.ts"), COMMITTED).unwrap();
    git(&repository, &["add", "--all"]);
    git(&repository, &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "--quiet", "--message=start"]);
    std::fs::write(repository.join("save.ts"), format!("{COMMITTED}void load();\n")).unwrap();
    repository
}

fn answer_after(agent: &str, payload: &Value) -> Value {
    let mut hook = Command::new(program())
        .args(["hook", "post-edit", &format!("--agent={agent}")])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    hook.stdin.take().unwrap().write_all(payload.to_string().as_bytes()).unwrap();
    let finished = hook.wait_with_output().unwrap();
    assert!(finished.status.success());
    serde_json::from_slice(&finished.stdout).unwrap_or_default()
}

fn text_in(answer: &Value) -> &str {
    answer["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default()
}

fn claude_edit(file_path: &Path) -> Value {
    json!({ "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": { "file_path": file_path } })
}

#[test]
fn each_agent_is_told_of_the_problems_on_the_lines_it_changed_and_of_no_others() {
    let repository = repository_with_a_lost_promise("told");
    let save_path = repository.join("save.ts");
    let patch = "*** Begin Patch\n*** Update File: save.ts\n@@\n+void load();\n*** End Patch";
    let codex_edit = json!({ "tool_name": "apply_patch", "cwd": repository, "tool_input": { "command": patch } });
    for (agent, payload) in [("claude", claude_edit(&save_path)), ("codex", codex_edit)] {
        let answer = answer_after(agent, &payload);
        assert_eq!(answer["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(
            text_in(&answer).starts_with("ERROR: no-lost-promises is broken on lines this edit wrote in save.ts. The edit is saved and the commit refuses what a change adds, so fix it now.\nWhy: the changed lines hold 1 promise nobody waits for;"),
            "{answer}"
        );
        assert!(text_in(&answer).contains("\n    save.ts:3 void load();\n      ^ typescript(no-floating-promises): "), "{answer}");
    }
    let agy_edit = json!({ "cwd": repository, "result": "File updated.", "error": "", "toolCall": { "name": "edit_file", "args": { "Path": save_path } } });
    assert!(answer_after("agy", &agy_edit)["overwriteResult"].as_str().unwrap().starts_with("File updated.\n\nERROR: no-lost-promises"));
    let mut unanswered = agy_edit;
    unanswered["result"] = Value::Null;
    assert_eq!(answer_after("agy", &unanswered), json!({}));
}

#[test]
fn a_moved_file_is_compared_with_the_one_it_came_from_and_a_clean_or_unread_edit_is_met_with_silence() {
    let repository = repository_with_a_lost_promise("moved-edit");
    std::fs::rename(repository.join("save.ts"), repository.join("moved.ts")).unwrap();
    let patch = "*** Begin Patch\n*** Update File: save.ts\n*** Move to: moved.ts\n@@\n+void load();\n*** End Patch";
    let answer = answer_after("codex", &json!({ "tool_name": "apply_patch", "cwd": repository, "tool_input": { "command": patch } }));
    assert_eq!(text_in(&answer).matches("moved.ts:").collect::<Vec<_>>().len(), 1, "{answer}");
    std::fs::write(repository.join("clean.ts"), "export const limit = 1;\n").unwrap();
    std::fs::write(repository.join("half.ts"), "export const limit = (;\n").unwrap();
    for quiet_path in ["clean.ts", "half.ts", "gone.ts"] {
        assert_eq!(answer_after("claude", &claude_edit(&repository.join(quiet_path))), Value::Null, "{quiet_path}");
    }
    let uppercase = repository.join("UPPER.TS");
    std::fs::write(&uppercase, COMMITTED).unwrap();
    let upper_answer = answer_after("claude", &claude_edit(&uppercase));
    assert!(text_in(&upper_answer).contains("UPPER.TS:2 load();"), "{upper_answer}");
}
