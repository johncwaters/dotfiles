mod agent;
mod build;
mod commit;
mod crash_log;
mod file_kind;
mod generated;
mod growth;
mod judge;
mod language;
mod linters;
mod memory;
mod pattern;
mod renames;
mod rule;
mod rules;
mod samples;
mod source;
mod text;

use agent::Agent;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: agent-lint hook <pre-edit|post-edit> --agent=<claude|codex|agy>
       agent-lint commit --base <tree> --head <tree> --json
       agent-lint rules --json | tools --json | self-test [--linters] | doctor | version";
const COULD_NOT_RUN: u8 = 2;

fn printed_with(exit_code: ExitCode, text: &str) -> ExitCode {
    if writeln!(std::io::stdout(), "{text}").is_err() {
        return ExitCode::from(COULD_NOT_RUN);
    }
    exit_code
}

fn printed(text: &str) -> ExitCode {
    printed_with(ExitCode::SUCCESS, text)
}

fn refusal_for(agent: Agent, payload_text: &str) -> Option<String> {
    let payload: Value = serde_json::from_str(payload_text).ok()?;
    let refusals = judge::refused_writes(&agent.changes_of(&payload), rules::ALL);
    let texts: Vec<String> = refusals.into_iter().map(|refusal| refusal.text).collect();
    (!texts.is_empty()).then(|| agent.refusal(&texts.join("\n\n")).to_string())
}

fn judge_write(agent_flag: &str) -> ExitCode {
    let (Some(agent), Ok(payload_text)) = (Agent::from_flag(agent_flag), std::io::read_to_string(std::io::stdin())) else {
        return ExitCode::SUCCESS;
    };
    let Ok(Some(refusal)) = std::panic::catch_unwind(|| refusal_for(agent, &payload_text)) else {
        return ExitCode::SUCCESS;
    };
    printed(&refusal)
}

fn ignore_edit() -> ExitCode {
    match std::io::copy(&mut std::io::stdin(), &mut std::io::sink()) {
        Ok(_) | Err(_) => ExitCode::SUCCESS,
    }
}

fn judge_commit(base_tree: &str, head_tree: &str) -> ExitCode {
    let judged = std::panic::catch_unwind(|| commit::verdict(Path::new("."), base_tree, head_tree));
    let verdict = judged.unwrap_or_else(|_| Err("a rule crashed; agent-lint doctor shows where".to_owned()));
    match verdict {
        Ok(refusals) if refusals.is_clean() => printed(&refusals.to_json().to_string()),
        Ok(refusals) => printed_with(ExitCode::FAILURE, &refusals.to_json().to_string()),
        Err(reason) => {
            eprintln!("ERROR: agent-lint could not judge this commit: {reason}");
            ExitCode::from(COULD_NOT_RUN)
        }
    }
}

fn list_rules() -> ExitCode {
    let described: Vec<Value> = rules::ALL
        .iter()
        .map(|rule| {
            let languages: Vec<&str> = rule.languages().into_iter().map(language::Language::name).collect();
            json!({ "id": rule.id, "stage": rule.stage.name(), "languages": languages, "why": rule.why, "instead": rule.instead })
        })
        .collect();
    printed(&Value::from(described).to_string())
}

fn list_edit_tools() -> ExitCode {
    let tools_by_agent: serde_json::Map<String, Value> = Agent::ALL.iter().map(|agent| (agent.name().to_owned(), Value::from(agent.edit_tools()))).collect();
    printed(&Value::from(tools_by_agent).to_string())
}

fn run_self_test(through_linters: fn(&[&'static rule::Rule]) -> Vec<String>) -> ExitCode {
    let failures: Vec<String> = rules::ALL.iter().flat_map(|rule| samples::failures_of(rule)).chain(through_linters(rules::ALL)).collect();
    if failures.is_empty() {
        return printed(&format!("{} rule(s) refuse and pass their samples", rules::ALL.len()));
    }
    printed_with(ExitCode::FAILURE, &failures.join("\n"))
}

fn examine() -> ExitCode {
    let crashes = crash_log::crashes_of_this_build().into_iter().map(|crash| format!("crashed at {crash}"));
    let problems: Vec<String> = build::staleness().into_iter().chain(crashes).collect();
    if problems.is_empty() {
        return printed(&format!("agent-lint {} matches its source and has not crashed", build::SOURCE_HASH));
    }
    printed_with(ExitCode::FAILURE, &problems.join("\n"))
}

fn main() -> ExitCode {
    crash_log::record_every_crash();
    memory::cap();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["hook", "pre-edit", agent_flag] => judge_write(agent_flag),
        ["hook", "post-edit", _] => ignore_edit(),
        ["commit", "--base", base_tree, "--head", head_tree, "--json"] => judge_commit(base_tree, head_tree),
        ["rules", "--json"] => list_rules(),
        ["tools", "--json"] => list_edit_tools(),
        ["self-test"] => run_self_test(|_| Vec::new()),
        ["self-test", "--linters"] => run_self_test(linters::failures_through_linters),
        ["doctor"] => examine(),
        ["version"] => printed(build::SOURCE_HASH),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(COULD_NOT_RUN)
        }
    }
}
