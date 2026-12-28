mod agent;
mod build;
mod call_target;
mod commit;
mod crash_log;
mod deadline;
mod file_kind;
mod generated;
mod git;
mod growth;
mod judge;
mod language;
mod linters;
mod memory;
mod module_paths;
mod pattern;
mod renames;
mod repository_lint;
mod rule;
mod rules;
mod running_program;
mod samples;
mod source;
mod text;
mod usage_log;

use agent::Agent;
use commit::Question;
use judge::Refusal;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use usage_log::UsageEntry;

const USAGE: &str = "usage: agent-lint hook <pre-edit|post-edit> --agent=<claude|codex|agy>
       agent-lint commit --base <tree> --head <tree> [--whole <folder>]... [--rules <folder>] --json
       agent-lint check-rules <folder>
       agent-lint rules --json | tools --json | self-test [--linters] | doctor | version";
const COULD_NOT_RUN: u8 = 2;
const MAX_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

fn printed_with(exit_code: ExitCode, text: &str) -> ExitCode {
    if writeln!(std::io::stdout(), "{text}").is_err() {
        return ExitCode::from(COULD_NOT_RUN);
    }
    exit_code
}

fn printed(text: &str) -> ExitCode {
    printed_with(ExitCode::SUCCESS, text)
}

fn joined_texts(refusals: Vec<Refusal>) -> String {
    refusals.into_iter().map(|refusal| refusal.text).collect::<Vec<_>>().join("\n\n")
}

struct HookAnswer {
    reply: Option<Value>,
    rules: Vec<String>,
}

struct HookSpec {
    stage: &'static str,
    budget: Duration,
    hit_outcome: &'static str,
    answer_to: fn(Agent, &Value) -> HookAnswer,
}

enum PayloadRead {
    Ok(String),
    Oversized,
    Unreadable,
}

fn rule_ids(refusals: &[Refusal]) -> Vec<String> {
    refusals.iter().map(|refusal| refusal.rule.id.to_owned()).collect()
}

fn refusal_for(agent: Agent, payload: &Value) -> HookAnswer {
    let refusals = judge::refused_writes(&agent.changes_of(payload), rules::ALL);
    let rules = rule_ids(&refusals);
    let text = joined_texts(refusals);
    HookAnswer { reply: (!text.is_empty()).then(|| agent.refusal(&text)), rules }
}

fn words_after(agent: Agent, payload: &Value) -> HookAnswer {
    let refusals = judge::refused_edits(&agent.edited_files(payload), rules::ALL);
    let rules = rule_ids(&refusals);
    HookAnswer { reply: agent.words_after_an_edit(payload, &joined_texts(refusals)), rules }
}

fn read_hook_payload() -> PayloadRead {
    let mut bytes = Vec::new();
    let Ok(size) = std::io::stdin().take(MAX_PAYLOAD_BYTES as u64 + 1).read_to_end(&mut bytes) else {
        return PayloadRead::Unreadable;
    };
    if size > MAX_PAYLOAD_BYTES {
        return PayloadRead::Oversized;
    }
    String::from_utf8(bytes).map_or(PayloadRead::Unreadable, PayloadRead::Ok)
}

fn record_hook_error(stage: &str, agent: &str, outcome: &str, started: Instant, detail: &str) -> ExitCode {
    usage_log::record(&UsageEntry { command: stage, agent, outcome, duration_ms: started.elapsed().as_millis(), rules: &[], detail });
    ExitCode::SUCCESS
}

fn answer_hook(spec: &HookSpec, agent_flag: &str) -> ExitCode {
    let started = Instant::now();
    deadline::within(spec.budget, || {
        let Some(agent) = Agent::from_flag(agent_flag) else {
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).ok();
            return record_hook_error(spec.stage, agent_flag, "invalid_agent", started, "unknown agent flag");
        };
        let payload_text = match read_hook_payload() {
            PayloadRead::Ok(text) => text,
            PayloadRead::Oversized => return record_hook_error(spec.stage, agent.name(), "oversized_payload", started, "payload exceeded limit"),
            PayloadRead::Unreadable => return record_hook_error(spec.stage, agent.name(), "bad_payload", started, "unreadable stdin"),
        };
        let payload: Value = match serde_json::from_str(&payload_text) {
            Ok(parsed) => parsed,
            Err(error) => return record_hook_error(spec.stage, agent.name(), "bad_payload", started, &error.to_string()),
        };
        let Ok(answer) = std::panic::catch_unwind(|| (spec.answer_to)(agent, &payload)) else {
            return record_hook_error(spec.stage, agent.name(), "panic", started, "hook panicked");
        };
        let expired = deadline::is_expired();
        let has_hit = !answer.rules.is_empty();
        let (outcome, detail) = match (has_hit, expired) {
            (true, true) => (spec.hit_outcome, "deadline expired"),
            (true, false) => (spec.hit_outcome, ""),
            (false, true) => ("timeout", ""),
            (false, false) => ("allow", ""),
        };
        usage_log::record(&UsageEntry { command: spec.stage, agent: agent.name(), outcome, duration_ms: started.elapsed().as_millis(), rules: &answer.rules, detail });
        answer.reply.map_or(ExitCode::SUCCESS, |reply| printed(&reply.to_string()))
    })
}

fn refuse_usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(COULD_NOT_RUN)
}

fn judge_commit(base_tree: &str, head_tree: &str, options: &[&str]) -> ExitCode {
    let started = Instant::now();
    let Some(question) = Question::of([base_tree, head_tree], options) else {
        usage_log::record(&UsageEntry { command: "commit", agent: "-", outcome: "error", duration_ms: started.elapsed().as_millis(), rules: &[], detail: "invalid commit arguments" });
        return refuse_usage();
    };
    let judged = std::panic::catch_unwind(|| commit::verdict(Path::new("."), &question));
    let Ok(verdict) = judged else {
        let reason = "a rule crashed; agent-lint doctor shows where";
        usage_log::record(&UsageEntry { command: "commit", agent: "-", outcome: "panic", duration_ms: started.elapsed().as_millis(), rules: &[], detail: reason });
        eprintln!("ERROR: agent-lint could not judge this commit: {reason}");
        return ExitCode::from(COULD_NOT_RUN);
    };
    match verdict {
        Ok(refusals) => {
            let rules = refusals.refusal_rules();
            let outcome = if refusals.is_clean() { "clean" } else { "refuse" };
            let detail = if refusals.unjudged().is_empty() { String::new() } else { format!("unjudged: {}", refusals.unjudged().join("; ")) };
            usage_log::record(&UsageEntry { command: "commit", agent: "-", outcome, duration_ms: started.elapsed().as_millis(), rules: &rules, detail: &detail });
            let exit_code = if refusals.is_clean() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
            printed_with(exit_code, &refusals.to_json().to_string())
        }
        Err(reason) => {
            usage_log::record(&UsageEntry { command: "commit", agent: "-", outcome: "error", duration_ms: started.elapsed().as_millis(), rules: &[], detail: &reason });
            eprintln!("ERROR: agent-lint could not judge this commit: {reason}");
            ExitCode::from(COULD_NOT_RUN)
        }
    }
}

fn check_rules(rule_folder: &str) -> ExitCode {
    let started = Instant::now();
    let checked = repository_lint::rule_check::rules_that_do_not_run(Path::new(rule_folder));
    let (problems, outcome, detail) = match checked {
        Ok(problems) if problems.is_empty() => (problems, "clean", String::new()),
        Ok(problems) => {
            let detail = problems.join("; ");
            (problems, "error", detail)
        }
        Err(reason) => (vec![reason.clone()], "error", reason),
    };
    usage_log::record(&UsageEntry { command: "check-rules", agent: "-", outcome, duration_ms: started.elapsed().as_millis(), rules: &[], detail: &detail });
    let exit_code = if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    printed_with(exit_code, &problems.join("\n"))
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
        ["hook", "pre-edit", agent_flag] => answer_hook(&HookSpec { stage: "pre-edit", budget: deadline::PRE_EDIT_BUDGET, hit_outcome: "refuse", answer_to: refusal_for }, agent_flag),
        ["hook", "post-edit", agent_flag] => answer_hook(&HookSpec { stage: "post-edit", budget: deadline::POST_EDIT_BUDGET, hit_outcome: "warn", answer_to: words_after }, agent_flag),
        ["commit", "--base", base_tree, "--head", head_tree, options @ .., "--json"] => judge_commit(base_tree, head_tree, options),
        ["check-rules", rule_folder] => check_rules(rule_folder),
        ["rules", "--json"] => list_rules(),
        ["tools", "--json"] => list_edit_tools(),
        ["self-test"] => run_self_test(|_| Vec::new()),
        ["self-test", "--linters"] => run_self_test(repository_lint::samples::failures_through_linters),
        ["doctor"] => examine(),
        ["version"] => printed(build::SOURCE_HASH),
        _ => refuse_usage(),
    }
}
