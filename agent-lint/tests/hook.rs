use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn hook_output(agent: &str, payload_text: &str) -> Output {
    let mut hook = Command::new(program())
        .args(["hook", "pre-edit", &format!("--agent={agent}")])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the hook starts");
    hook.stdin.take().expect("the hook reads stdin").write_all(payload_text.as_bytes()).expect("the payload is written");
    hook.wait_with_output().expect("the hook exits")
}

fn manifest_directory() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").filter(|value| !value.is_empty()).map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from)
}

fn recorded_payload(name: &str) -> String {
    let payload_path = manifest_directory().join("tests/payloads").join(name);
    std::fs::read_to_string(payload_path).expect("the payload exists")
}

fn refusal_text(agent: &str, payload_text: &str) -> String {
    let output = hook_output(agent, payload_text);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&output.stdout).expect("the refusal is JSON");
    let reason = if agent == "agy" { &reply["reason"] } else { &reply["hookSpecificOutput"]["permissionDecisionReason"] };
    reason.as_str().expect("the refusal carries its text").to_owned()
}

fn assert_silent_pass(agent: &str, payload_text: &str) {
    let output = hook_output(agent, payload_text);
    assert!(output.status.success(), "{payload_text}");
    assert!(output.stdout.is_empty(), "{payload_text}");
    assert!(output.stderr.is_empty(), "{payload_text}");
}

fn claude_payload(tool_name: &str, tool_input: Value) -> String {
    json!({ "hook_event_name": "PreToolUse", "tool_name": tool_name, "tool_input": tool_input }).to_string()
}

#[test]
fn claude_code_write_adding_an_else_is_refused_in_its_reply_shape() {
    let output = hook_output("claude", &recorded_payload("claude-write.json"));
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(reply["hookSpecificOutput"]["permissionDecision"], "deny");
    let reason = refusal_text("claude", &recorded_payload("claude-write.json"));
    assert!(reason.starts_with("ERROR: no-else refused this write to deck.ts.\nWhy: it adds 1 else branch;"), "{reason}");
    assert!(reason.contains("if (!ready) return stop();"), "{reason}");
}

#[test]
fn codex_apply_patch_adding_an_elif_and_an_else_is_refused() {
    let reason = refusal_text("codex", &recorded_payload("codex-apply-patch.json"));
    assert!(reason.starts_with("ERROR: no-else refused this write to deck.py.\nWhy: it adds 2 else branches;"), "{reason}");
    assert!(reason.contains("    elif late:\n    else:"), "{reason}");
}

#[test]
fn agy_edit_file_adding_an_else_is_refused_in_its_reply_shape() {
    let output = hook_output("agy", &recorded_payload("agy-edit-file.json"));
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["decision"], "deny");
    assert!(refusal_text("agy", &recorded_payload("agy-edit-file.json")).contains("refused this write to deck.rs"));
}

#[test]
fn an_edit_is_judged_against_the_file_on_disk() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let file_path = directory.join("existing-branch.ts");
    let branch = "if (ready) { start(); } else { stop(); }";
    std::fs::write(&file_path, format!("{branch}\nfinish();\nfinish();\n")).unwrap();
    let moved = json!({ "file_path": file_path, "content": format!("finish();\n{branch}\n") });
    assert_silent_pass("claude", &claude_payload("Write", moved));
    let every = json!({ "file_path": file_path, "old_string": "finish();", "new_string": branch, "replace_all": true });
    assert!(refusal_text("claude", &claude_payload("Edit", every)).contains("it adds 2 else branches;"));
    let patch = format!("*** Begin Patch\n*** Update File: existing-branch.ts\n@@\n {branch}\n-finish();\n+if (late) {{ wait(); }} else {{ leave(); }}\n*** End Patch");
    let patched = json!({ "tool_name": "apply_patch", "cwd": directory, "tool_input": { "command": patch } });
    assert!(refusal_text("codex", &patched.to_string()).contains("    if (late) { wait(); } else { leave(); }"));
}

#[test]
fn codex_markers_with_stray_spaces_still_have_their_patch_judged() {
    let patches = [
        "*** Begin Patch \n*** Environment ID: remote\n *** Add File: deck.ts \n+BRANCH\n *** End Patch",
        "*** Begin Patch\n*** Update File: deck.ts \n*** Move to: moved.ts \n@@ \n-start();\n+BRANCH\n*** End of File \n\n*** End Patch",
    ];
    for patch in patches {
        let command = patch.replace("BRANCH", "if (late) { wait(); } else { leave(); }");
        let payload = json!({ "tool_name": "apply_patch", "cwd": "/nonexistent", "tool_input": { "command": command } });
        assert!(refusal_text("codex", &payload.to_string()).contains("it adds 1 else branch;"));
    }
}

#[test]
fn an_edit_whose_line_ends_or_quotes_differ_from_the_file_is_still_judged_whole() {
    let file_path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("other-letters.py");
    std::fs::write(&file_path, "def run(ready):\r\n    if ready:\r\n        start(\u{201C}now\u{201D})\r\n    stop()\r\n").unwrap();
    let edit = json!({ "file_path": file_path, "old_string": "        start(\"now\")\n    stop()", "new_string": "        start(\"now\")\n    else:\n        stop()" });
    assert!(refusal_text("claude", &claude_payload("Edit", edit)).contains("it adds 1 else branch;"));
}

#[test]
fn branches_in_shapes_that_once_slipped_through_are_refused() {
    let shapes = [
        ("deck.rs", "fn run() {\n    for card in deck {\n        if card.ready { start(card) } else { stop(card) }\n    }\n}"),
        ("deck.rs", "fn run() {\n    select! { _ = wait => { if a { for b in c { start(b); } } else { if d { stop(); } } } }\n}"),
        ("deck.lua", "if ready then start() elseif late then stop() end"),
        ("deck.php", "<?php if ($ready) { start(); } elseif ($late) { stop(); }"),
        ("deck", "#!/usr/bin/env perl\nif ($ready) { start(); } else { stop(); }"),
        ("deck.command", "#!/bin/bash\nif ready; then start; else stop; fi"),
    ];
    for (file_name, content) in shapes {
        let written = json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content });
        assert!(refusal_text("claude", &claude_payload("Write", written)).contains("it adds 1 else branch;"), "{file_name}: {content}");
    }
}

#[test]
fn a_one_line_bundle_with_thousands_of_branches_is_refused_within_the_memory_cap() {
    let bundle = format!("if (ready) {{ start(); }} else {{ stop(); }}{}", ";".repeat(15)).repeat(18_000);
    let reason = refusal_text("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/bundle.js", "content": bundle })));
    assert!(reason.contains("it adds 18000 else branches;"));
    assert!(reason.len() < 1000, "{}", reason.len());
}

#[cfg(target_os = "linux")]
#[test]
fn the_program_caps_its_own_memory_before_it_reads_a_payload() {
    let mut hook = Command::new(program())
        .args(["hook", "pre-edit", "--agent=claude"])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut payload = hook.stdin.take().unwrap();
    let more_than_a_pipe_holds = vec![b' '; 4 * 1024 * 1024];
    payload.write_all(&more_than_a_pipe_holds).unwrap();
    let limits = std::fs::read_to_string(format!("/proc/{}/limits", hook.id())).unwrap();
    drop(payload);
    assert!(hook.wait().unwrap().success());
    let memory_limit = limits.lines().find(|line| line.starts_with("Max address space")).unwrap();
    assert_eq!(memory_limit.split_whitespace().nth(3), Some("1073741824"), "{memory_limit}");
}

#[test]
fn a_duration_named_by_the_tool_or_the_caller_that_reads_it_passes_and_any_other_is_refused() {
    let written = |file_name: &str, content: &str| claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content }));
    let stand_in = "def fake_open(address, timeout=10):\n    return address\n";
    for settings_file in ["gunicorn.conf.py", "settings/parts/mail.py", "settings_local.py", "hypercorn_config.py", "conf/production.py"] {
        assert_silent_pass("claude", &written(settings_file, "timeout = 30\n"));
        assert!(refusal_text("claude", &written(settings_file, stand_in)).contains("durations-name-their-unit"));
    }
    assert_silent_pass("claude", &written("tests/test_deck.py", stand_in));
    assert!(refusal_text("claude", &written("tests/test_deck.py", "timeout = 30\n")).contains("durations-name-their-unit"));
    assert!(refusal_text("claude", &written("deck.py", "timeout = 30\n")).contains("durations-name-their-unit"));
}

#[test]
fn a_size_is_measured_whatever_the_file_holds_and_a_long_test_or_migration_passes() {
    let written = |file_path: &str, content: &str| claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_path}"), "content": content }));
    let long_rust = format!("fn copy() {{\n    find(\"src/*.rs\");\n{}}}\n", "    copy_one();\n".repeat(70));
    assert!(refusal_text("claude", &written("src/copy.rs", &long_rust)).contains("copy has 71 lines"));
    assert_silent_pass("claude", &written("tests/copy.rs", &long_rust));
    let long_dart = format!("void up() {{\n{}}}\n", "  addColumn();\n".repeat(70));
    assert!(refusal_text("claude", &written("lib/schema.dart", &long_dart)).contains("up has 71 lines"));
    assert_silent_pass("claude", &written("lib/migrations/schema.dart", &long_dart));
    let long_lines = [("bin/deploy", format!("#!/usr/bin/env fish\n{}", "echo ready\n".repeat(501))), ("orders.py", format!("{}\n", "orders.append(1)  \n".repeat(80_000)))];
    for (file_path, content) in long_lines {
        assert!(refusal_text("claude", &written(file_path, &content)).contains("max-file-lines"), "{file_path}");
    }
    let long_dart_after_a_getter = format!("class Cafe {{\n  int get menü => 1;\n}}\n{long_dart}");
    assert!(refusal_text("claude", &written("lib/cafe.dart", &long_dart_after_a_getter)).contains("up has 71 lines"));
}

#[test]
fn a_fragment_that_does_not_parse_is_still_refused_for_its_else() {
    let fragment = json!({ "file_path": "/nonexistent/deck.ts", "old_string": "start();", "new_string": "} else {" });
    assert!(refusal_text("claude", &claude_payload("Edit", fragment)).contains("it adds 1 else branch;"));
}

#[test]
fn writes_that_add_no_else_and_calls_the_hook_cannot_read_pass_silently() {
    let exempt = "fn size(is_ready: bool) -> u8 {\n    let Some(deck) = load() else { return 0; };\n    if is_ready { deck.wide } else { deck.narrow }\n}\n";
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/deck.rs", "content": exempt })));
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/notes.md", "content": "or else" })));
    assert_silent_pass("claude", &claude_payload("Bash", json!({ "command": "if a; then b; else c; fi" })));
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": 42, "content": {} })));
    assert_silent_pass("codex", &json!({ "tool_name": "apply_patch", "tool_input": { "command": "*** Begin Patch\n*** Update File: deck.ts\n@@\nunreadable" } }).to_string());
    assert_silent_pass("agy", &json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "true" } } }).to_string());
    for malformed in ["", "malformed", "null", "[]", "{}"] {
        assert_silent_pass("claude", malformed);
        assert_silent_pass("codex", malformed);
        assert_silent_pass("agy", malformed);
    }
    assert_silent_pass("unknown", &recorded_payload("claude-write.json"));
}

#[test]
fn a_linter_finding_is_refused_alike_in_all_three_agents() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let written = "show(cards.at(0)!);";
    std::fs::write(directory.join("linted.ts"), "show(cards);\n").unwrap();
    let claude = json!({ "file_path": directory.join("linted.ts"), "old_string": "show(cards);", "new_string": written });
    let patch = format!("*** Begin Patch\n*** Update File: linted.ts\n@@\n-show(cards);\n+{written}\n*** End Patch");
    let codex = json!({ "tool_name": "apply_patch", "cwd": directory, "tool_input": { "command": patch } });
    let agy = json!({ "toolCall": { "name": "edit_file", "args": { "Path": directory.join("linted.ts"), "Edits": [{ "Target": "show(cards);", "Replacement": written }] } } });
    for (agent, payload_text) in [("claude", claude_payload("Edit", claude)), ("codex", codex.to_string()), ("agy", agy.to_string())] {
        let reason = refusal_text(agent, &payload_text);
        assert!(reason.starts_with("ERROR: no-non-null-assertions refused this write to linted.ts.\nWhy: it adds 1 non-null `!`;"), "{agent}: {reason}");
        assert!(reason.contains(written), "{agent}: {reason}");
    }
}

#[test]
fn code_still_being_written_and_code_a_linter_misreads_pass() {
    let correct = [
        ("deck.ts", "import { load } from './cards.ts';\n\nconst size = 3;\nexport const draw = () => shuffle();\n"),
        ("deck.py", "import json\n\n\ndef draw() -> Card:\n    size = 3\n    return shuffle()\n"),
        ("deck.sh", "#!/usr/bin/env bash\nsource ./cards.sh\nsize=3\necho \"$deck\"\n"),
        ("hint.sh", "#!/usr/bin/env bash\nCARGO_HOME= show \"~/.profile\"\n"),
        (".zshrc", "path=($HOME/bin $path)\nsource $ZSH/oh-my-zsh.sh\n"),
        ("List.svelte", "<script>\n  let cards = [];\n  const add = (card) => {\n    cards.push(card);\n    cards = cards;\n  };\n</script>\n<button on:click={add}>Add</button>\n"),
        ("deck.test.ts", "expect(deck.cards).to.be.empty;\n"),
        ("ansi.ts", "export const CURSOR_MOVE = /\\x1b\\[[0-9;]*H/;\n"),
    ];
    for (file_name, content) in correct {
        assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content })));
    }
}

#[test]
fn a_shell_script_repaired_where_the_linter_stopped_reading_is_not_charged_for_the_lines_below() {
    let script = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("stray.sh");
    std::fs::write(&script, "#!/usr/bin/env bash\necho ready\nfi\ncp $1 .\n").unwrap();
    assert_silent_pass("claude", &claude_payload("Edit", json!({ "file_path": script, "old_string": "fi\ncp", "new_string": "cp" })));
}

#[test]
fn a_file_an_edit_creates_and_a_script_named_only_by_its_first_line_reach_the_linters() {
    let created = json!({ "file_path": "/nonexistent/deck.ts", "old_string": "", "new_string": "show(cards.at(0)!);\n" });
    assert!(refusal_text("claude", &claude_payload("Edit", created)).starts_with("ERROR: no-non-null-assertions "));
    let nameless = json!({ "file_path": "/nonexistent/deck", "content": "#!/usr/bin/env node\nvar total = 1;\nshow(total);\n" });
    assert!(refusal_text("claude", &claude_payload("Write", nameless)).starts_with("ERROR: no-var "));
}

#[test]
fn a_new_unit_test_is_refused_and_a_test_that_starts_the_program_passes() {
    let suite = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("suite");
    for folder in ["helpers", "tests", "src"] {
        std::fs::create_dir_all(suite.join(folder)).unwrap();
    }
    std::fs::write(suite.join("helpers/start-deck.ts"), "import { spawn } from \"node:child_process\";\nexport const startDeck = () => spawn(\"deck\");\n").unwrap();
    let written = |name: &str, content: &str| claude_payload("Write", json!({ "file_path": suite.join(name), "content": content }));
    let refused = [
        ("price.test.ts", "import { priceOf } from \"./price\";\ntest(\"adds tax\", () => {\n  expect(priceOf(1)).toBe(2);\n});\n"),
        ("test_price.py", "from price import price_of\n\n\ndef test_adds_tax() -> None:\n    assert price_of(1) == 2\n"),
        ("src/price.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds_tax() {\n        assert_eq!(super::price_of(1), 2);\n    }\n}\n"),
        ("mocked.test.ts", "import { spawn } from \"node:child_process\";\njest.mock(\"node:child_process\");\ntest(\"starts the deck\", () => {\n  expect(spawn(\"deck\")).toBeUndefined();\n});\n"),
        ("quoted.test.ts", "test(\"names the call\", () => {\n  expect(callIn(\"spawnSync('deck')\")).toBe(\"spawnSync\");\n});\n"),
        ("narrow.test.ts", "\u{feff}test(\"adds tax\", () => {\n  expect(priceOf(1)).toBe(2);\n});\n"),
    ];
    for (name, content) in refused {
        let reason = refusal_text("claude", &written(name, content));
        assert!(reason.contains("ERROR: no-unit-tests refused"), "{reason}");
    }
    let passing = [
        ("deck.test.ts", "import { spawnSync } from \"node:child_process\";\ntest(\"prints the deck\", () => {\n  expect(spawnSync(\"deck\").status).toBe(0);\n});\n"),
        ("served.test.ts", "import { startDeck } from \"./helpers/start-deck\";\ntest(\"serves the deck\", () => {\n  expect(startDeck().pid).toBeGreaterThan(0);\n});\n"),
        ("deck.e2e.ts", "test(\"shows the deck\", async ({ page }) => {\n  await page.goto(\"/\");\n});\n"),
        ("tests/deck.rs", "#[test]\nfn reads_the_deck() {\n    assert!(deck::read(\"a\").is_ok());\n}\n"),
    ];
    for (name, content) in passing {
        assert_silent_pass("claude", &written(name, content));
    }
    let file_path = suite.join("covered.test.ts");
    std::fs::write(&file_path, "test(\"adds tax\", () => {\n  expect(priceOf(1)).toBe(2);\n});\n").unwrap();
    let assertion = json!({ "file_path": file_path, "old_string": "toBe(2);\n", "new_string": "toBe(2);\n  expect(priceOf(2)).toBe(4);\n" });
    assert_silent_pass("claude", &claude_payload("Edit", assertion));
    let driven = suite.join("driven.test.ts");
    std::fs::write(&driven, passing[0].1).unwrap();
    let swapped = refusal_text("claude", &written("driven.test.ts", refused[0].1));
    assert!(swapped.contains("ERROR: no-unit-tests refused"), "{swapped}");
}

#[cfg(unix)]
#[test]
fn pipe_targets_oversized_payloads_and_huge_edits_exit_silently_without_hanging() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bounds-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let pipe_path = directory.join("pipe.ts");
    assert!(Command::new("mkfifo").arg(&pipe_path).status().unwrap().success());
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": pipe_path, "content": "export const ok = 1;\n" })));

    let oversized = format!("[{}]", vec!["{}"; 3_000_000].join(","));
    let mut oversized_hook = Command::new(program())
        .args(["hook", "pre-edit", "--agent=claude"])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    oversized_hook.stdin.take().unwrap().write_all(oversized.as_bytes()).ok();
    let oversized_output = oversized_hook.wait_with_output().unwrap();
    assert!(oversized_output.status.success());
    assert!(oversized_output.stdout.is_empty());
    assert!(oversized_output.stderr.is_empty());

    let seed_path = directory.join("seed.ts");
    std::fs::write(&seed_path, "x\n").unwrap();
    let growing_replacement = format!("{}x", "y".repeat(2000));
    let edits: Vec<Value> = (0..700).map(|_| json!({ "old_string": "x", "new_string": growing_replacement })).collect();
    assert_silent_pass("claude", &claude_payload("MultiEdit", json!({ "file_path": seed_path, "edits": edits })));

    let big_path = directory.join("big.ts");
    std::fs::write(&big_path, "a\n".repeat(50_000)).unwrap();
    let patch = format!("*** Begin Patch\n*** Update File: big.ts\n@@\n{} missing\n+b\n*** End Patch", " a\n".repeat(10_000));
    let codex_payload = json!({ "tool_name": "apply_patch", "cwd": directory, "tool_input": { "command": patch } }).to_string();
    assert_silent_pass("codex", &codex_payload);
}

#[test]
fn button_labels_normalize_attributes_across_dialects() {
    let refused = [
        ("page.html", "<script>el.innerHTML = '<input type=\"submit\" value=\"Submit\">';</script>\n", "action-button-labels"),
        ("page.html", "<script>el.innerHTML = `<input type=\"submit\" value=\"${isSaving ? 'Saving...' : 'Save'}\">`;</script>\n", "constant-button-labels"),
        ("page.html", "<script>const formHtml = \"<input value=\\\"Submit\\\" type=\\\"submit\\\"/>\";</script>\n", "action-button-labels"),
        ("page.html", "<script>const formHtml = \"<input type=\\\"submit\\\" value=\\\"Saving changes...\\\">\";</script>\n", "constant-button-labels"),
        ("page.html", "<script>const formHtml = \"<input type=\\\"submit\\\" value=\\\"Please wait\\\">\";</script>\n", "constant-button-labels"),
        ("Form.tsx", "export const submitControl = <input type={`submit`} value={`Saving...`} />;\n", "constant-button-labels"),
        ("page.html", "<input type=\"submit\" VALUE=\"Submit\">\n", "action-button-labels"),
        ("page.html", "<input type=submit value=Submit>\n", "action-button-labels"),
        ("page.html", "<div role=button>Submit</div>\n", "action-button-labels"),
        ("page.html", "<div ROLE=\"BUTTON\">Submit</div>\n", "action-button-labels"),
        ("page.html", "<div role=\" button \">Submit</div>\n", "action-button-labels"),
        ("page.html", "<script>el.innerHTML = \"<div role=\\\"button\\\">Submit</div>\";</script>\n", "action-button-labels"),
        ("App.vue", "<Button :label=\"'Saving...'\" />\n", "constant-button-labels"),
        ("App.vue", "<input type=\"submit\" V-BIND:VALUE=\"'Saving...'\" />\n", "constant-button-labels"),
        ("App.vue", "<input :type=\"'submit'\" value=\"Submit\" />\n", "action-button-labels"),
        ("App.vue", "<input v-bind:type=\"'submit'\" value=\"Saving...\" />\n", "constant-button-labels"),
        ("App.vue", "<div :role=\"'button'\">Submit</div>\n", "action-button-labels"),
        ("App.vue", "<Button :label=\"isSaving ? 'Saving...' : 'Save'\" />\n", "constant-button-labels"),
        ("App.vue", "<input type=\"submit\" :value=\"isSaving ? 'Saving...' : 'Save'\" />\n", "constant-button-labels"),
        ("page.html", "<button>Refreshing...</button>\n", "constant-button-labels"),
        ("page.html", "<button>Uploading 42%...</button>\n", "constant-button-labels"),
        ("page.html", "<button>Saving 3 of 5...</button>\n", "constant-button-labels"),
        ("page.html", "<button>Still loading...</button>\n", "constant-button-labels"),
        ("Form.tsx", "export const saveButton = <button>{isSaving ? translate(\"Saving...\", { ns: \"ui\" }) : \"Save\"}</button>;\n", "constant-button-labels"),
        ("Form.tsx", "export const saveButton = <button>{({ idle: \"Save\", saving: \"Saving...\" })[status]}</button>;\n", "constant-button-labels"),
        ("Form.tsx", "export const saveButton = <button>{\"Saving\"}...</button>;\n", "constant-button-labels"),
    ];
    for (file_name, content, expected_rule) in refused {
        let reason = refusal_text("claude", &claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content })));
        assert!(reason.contains(&format!("ERROR: {expected_rule} refused")), "{file_name} ({expected_rule}): {reason}");
    }
    let passing = [
        ("App.vue", "<template><button :aria-label=\"okLabel\"><svg /></button><input type=\"submit\" :value=\"submitLabel\" /></template>\n"),
        ("page.html", "<button TITLE=\"Submit\">Save profile</button>\n"),
        ("page.html", "<script>el.innerHTML = '<input type=\"text\" value=\"Submit\">';</script>\n"),
    ];
    for (file_name, content) in passing {
        assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content })));
    }
}

#[test]
fn ui_slop_does_not_double_count_quoted_markup_scripts() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("uislop-regions-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let benign_page = directory.join("benign.html");
    std::fs::write(&benign_page, "<script>\nconst cardMarkup = '<div class=\"hover:scale-105\">Card</div>';\n</script>\n").unwrap();
    assert_silent_pass(
        "claude",
        &claude_payload(
            "Edit",
            json!({
                "file_path": benign_page,
                "old_string": "const cardMarkup =",
                "new_string": "if (inputLength < 10) renderCard();\nconst cardMarkup ="
            }),
        ),
    );
    let smuggle_page = directory.join("smuggle.html");
    std::fs::write(&smuggle_page, "<script>\nif (inputLength < 10) renderCard();\nconst cardMarkup = '<div class=\"hover:scale-105\">Card</div>';\n</script>\n").unwrap();
    let smuggle_reason = refusal_text(
        "claude",
        &claude_payload(
            "Edit",
            json!({
                "file_path": smuggle_page,
                "old_string": "if (inputLength < 10) renderCard();",
                "new_string": "if (fieldLength < 10) renderCard();\nconst freshBadge = '<div class=\"animate-pulse\">New</div>';"
            }),
        ),
    );
    assert!(smuggle_reason.contains("ERROR: ui-slop-styles refused"), "{smuggle_reason}");
}

#[test]
fn generated_django_files_skip_style_rules_but_keep_suppressions() {
    let generated_migration = "# Generated by Django 5.0.1 on 2026-01-01 00:00\ndef apply(data):\n    active = False\n    return data if active else None\n";
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/0001_initial.py", "content": generated_migration })));
    let bom_generated = format!("\u{feff}{generated_migration}");
    assert_silent_pass("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/0001_bom.py", "content": bom_generated })));
    let suppressed_generated = "# Generated by Django 5.0.1 on 2026-01-01 00:00\ntotal = 1  # type: ignore\n";
    assert!(refusal_text("claude", &claude_payload("Write", json!({ "file_path": "/nonexistent/0002_next.py", "content": suppressed_generated }))).contains("ERROR: no-suppressions refused"));
}

fn wired_pre_edit_timeout_seconds(agent: &str, wiring_file: &str) -> f64 {
    let wiring_path = manifest_directory().parent().expect("crate sits inside repository").join(wiring_file);
    let wiring: Value = serde_json::from_str(&std::fs::read_to_string(&wiring_path).expect("hook wiring file exists")).expect("hook wiring is JSON");
    let expected_suffix = format!("hook pre-edit --agent={agent}");
    let has_pre_edit_command = |command: &str| command.strip_suffix(&expected_suffix).is_some_and(|prefix| prefix.ends_with("bin/agent-lint ") || prefix.ends_with("bin/agent-lint\" "));
    let limits_seconds: Vec<f64> = wiring["hooks"]["PreToolUse"]
        .as_array()
        .expect("PreToolUse hook list exists")
        .iter()
        .flat_map(|matcher_entry| matcher_entry["hooks"].as_array().into_iter().flatten())
        .filter(|hook_entry| hook_entry["command"].as_str().is_some_and(has_pre_edit_command))
        .map(|hook_entry| hook_entry["timeout"].as_f64().expect("pre-edit hook declares a numeric timeout"))
        .collect();
    assert_eq!(limits_seconds.len(), 1, "{wiring_file} must wire exactly one {expected_suffix} entry");
    let timeout_seconds = limits_seconds[0];
    assert!(timeout_seconds.is_finite() && timeout_seconds > 0.0, "{wiring_file} timeout must be positive");
    timeout_seconds
}

fn pre_edit_limit_seconds() -> f64 {
    [("claude", "ai/settings.base.json"), ("codex", "ai/codex-hooks.base.json"), ("agy", "ai/agy-hooks.base.json")]
        .into_iter()
        .map(|(agent, wiring_file)| wired_pre_edit_timeout_seconds(agent, wiring_file))
        .reduce(f64::min)
        .expect("at least one agent wiring file is configured")
}

#[test]
fn deeply_nested_expressions_finish_fast_and_still_refuse_violations() {
    let limit_seconds = pre_edit_limit_seconds();
    let depth = 100_000;
    let nested_brackets = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
    let nested_calls = format!("{}1{}", "f(".repeat(depth), ")".repeat(depth));
    let cases = [
        ("deep.ts", format!("if (ready) {{ start(); }} else {{ stop(); }}\nconst values = {nested_brackets};\n")),
        ("deep_call.ts", format!("if (ready) {{ start(); }} else {{ stop(); }}\nconst value = {nested_calls};\n")),
        ("deep.py", format!("if ready:\n    start()\nelse:\n    stop()\nvalues = {nested_brackets}\n")),
        ("deep_call.py", format!("if ready:\n    start()\nelse:\n    stop()\nvalue = {nested_calls}\n")),
        ("deep.rs", format!("fn main() {{ if ready {{ start(); }} else {{ stop(); }} let values = {nested_brackets}; }}\n")),
        ("deep_call.rs", format!("fn main() {{ if ready {{ start(); }} else {{ stop(); }} let value = {nested_calls}; }}\n")),
        ("deep.go", format!("package deep\nfunc run() {{ if ready {{ start() }} else {{ stop() }}; _ = {nested_brackets} }}\n")),
        ("deep_call.go", format!("package deep\nfunc run() {{ if ready {{ start() }} else {{ stop() }}; _ = {nested_calls} }}\n")),
    ];
    for (file_name, content) in cases {
        let started = std::time::Instant::now();
        let reason = refusal_text("claude", &claude_payload("Write", json!({ "file_path": format!("/nonexistent/{file_name}"), "content": content })));
        let elapsed_seconds = started.elapsed().as_secs_f64();
        assert!(elapsed_seconds < limit_seconds, "{file_name} took {elapsed_seconds:.2}s (hook limit is {limit_seconds:.2}s)");
        assert!(reason.contains("ERROR: no-else refused"), "{file_name}: {reason}");
    }
}

#[test]
fn one_hook_call_shares_one_deadline_across_files_and_keeps_earlier_refusals() {
    let limit_seconds = pre_edit_limit_seconds();
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("shared-deadline-multi-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let go_calls = format!("{}1{}", "f(".repeat(100_000), ")".repeat(100_000));
    for name in ["deep1.go", "deep2.go", "deep3.go"] {
        std::fs::write(directory.join(name), format!("package deep\nfunc run() {{\n\tstart()\n\t_ = {go_calls}\n}}\n")).unwrap();
    }
    let go_patch = [
        "*** Begin Patch",
        "*** Update File: deep1.go",
        "@@",
        "-\tstart()",
        "+\tif ready { start() } else { stop() }",
        "*** Update File: deep2.go",
        "@@",
        "-\tstart()",
        "+\tif ready { start() } else { stop() }",
        "*** Update File: deep3.go",
        "@@",
        "-\tstart()",
        "+\tif ready { start() } else { stop() }",
        "*** End Patch",
    ]
    .join("\n");
    let go_started = std::time::Instant::now();
    let go_output = hook_output("codex", &json!({ "tool_name": "apply_patch", "cwd": directory, "tool_input": { "command": go_patch } }).to_string());
    let go_elapsed = go_started.elapsed().as_secs_f64();
    assert!(go_output.status.success() && go_output.stderr.is_empty());
    assert!(go_elapsed < limit_seconds, "3x deep Go patch took {go_elapsed:.2}s (hook limit is {limit_seconds:.2}s)");
    if !go_output.stdout.is_empty() {
        let reply: Value = serde_json::from_slice(&go_output.stdout).unwrap();
        assert!(reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains("ERROR: no-else refused"));
    }
    let tangled = "a<".repeat(250_000);
    let mixed_patch = format!(
        "*** Begin Patch\n*** Add File: first.go\n+package first\n+func run() {{ if ready {{ start() }} else {{ stop() }} }}\n*** Add File: t1.ts\n+{tangled}\n*** Add File: t2.ts\n+{tangled}\n*** Add File: t3.ts\n+{tangled}\n*** End Patch"
    );
    let mixed_started = std::time::Instant::now();
    let mixed_reason = refusal_text("codex", &json!({ "tool_name": "apply_patch", "cwd": directory, "tool_input": { "command": mixed_patch } }).to_string());
    let mixed_elapsed = mixed_started.elapsed().as_secs_f64();
    assert!(mixed_elapsed < limit_seconds, "mixed patch with tangled files took {mixed_elapsed:.2}s (hook limit is {limit_seconds:.2}s)");
    assert!(mixed_reason.contains("ERROR: no-else refused this write to first.go."), "{mixed_reason}");
}

#[test]
fn one_hook_call_shares_one_deadline_for_a_deep_existing_file_without_false_refusals() {
    let limit_seconds = pre_edit_limit_seconds();
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("shared-deadline-rust-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let rust_calls = format!("{}1{}", "f(".repeat(280_000), ")".repeat(280_000));

    let clean_target = directory.join("deep280k_existing_else.rs");
    std::fs::write(&clean_target, format!("fn main() {{\n    if ready {{ start(); }} else {{ stop(); }}\n    run();\n    let value = {rust_calls};\n}}\n")).unwrap();
    let clean_edit = claude_payload("Edit", json!({ "file_path": clean_target, "old_string": "    run();", "new_string": "    finish();" }));
    let clean_started = std::time::Instant::now();
    assert_silent_pass("claude", &clean_edit);
    let clean_elapsed = clean_started.elapsed().as_secs_f64();
    assert!(clean_elapsed < limit_seconds, "clean edit on 280k Rust file took {clean_elapsed:.2}s (hook limit is {limit_seconds:.2}s)");

    let bad_target = directory.join("deep280k_bad_edit.rs");
    std::fs::write(&bad_target, format!("fn main() {{\n    start();\n    let value = {rust_calls};\n}}\n")).unwrap();
    let bad_edit = claude_payload("Edit", json!({ "file_path": bad_target, "old_string": "    start();", "new_string": "    if ready { start(); } else { stop(); }" }));
    let bad_started = std::time::Instant::now();
    let bad_output = hook_output("claude", &bad_edit);
    let bad_elapsed = bad_started.elapsed().as_secs_f64();
    assert!(bad_output.status.success() && bad_output.stderr.is_empty());
    assert!(bad_elapsed < limit_seconds, "bad edit on 280k Rust file took {bad_elapsed:.2}s (hook limit is {limit_seconds:.2}s)");
    if !bad_output.stdout.is_empty() {
        let reply: Value = serde_json::from_slice(&bad_output.stdout).unwrap();
        assert!(reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains("ERROR: no-else refused"));
    }
}
