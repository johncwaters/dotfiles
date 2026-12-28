import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { linterLocations } from "../lib/rules-run.ts";
import { builtProgramPath } from "../lib/target.ts";

const SKILL_DIRECTORY = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "skill-measure-test-"));
const checkout = path.join(sandbox, "checkout");
const runnerLog = path.join(sandbox, "runner.log");
const casesFolder = path.join(sandbox, "state", "dotfiles", "skill-loop", "cases", "sorting");
const env = {
  ...process.env, HOME: sandbox, XDG_STATE_HOME: path.join(sandbox, "state"), XDG_CACHE_HOME: path.join(sandbox, "cache"),
  GIT_CONFIG_GLOBAL: path.join(sandbox, "gitconfig"), PATH: `${path.join(sandbox, "bin")}:${process.env.PATH}`, RUNNER_LOG: runnerLog, SKILL_LOOP_FEWEST_FREE_BYTES: "0",
  RUSTUP_HOME: process.env.RUSTUP_HOME ?? path.join(os.homedir(), ".rustup"),
};
const STUB_RUNNER = `#!/usr/bin/env node
const fs = require("fs"), path = require("path");
const valueAfter = (flag) => process.argv[process.argv.indexOf(flag) + 1];
const evals = path.join(process.argv[4], "evals"), runs = Number(valueAfter("--runs")), report = valueAfter("--json");
const tracePath = path.join(path.dirname(report), "trace.jsonl");
const skillTexts = ["sorting", "numbering"].map((name) => fs.readFileSync(path.join(process.argv[4], "skills", name, "SKILL.md"), "utf8"));
if (process.env.CHECKED_SESSION) fs.mkdirSync(path.join(process.argv[4], "..", "grading", process.env.CHECKED_SESSION), { recursive: true });
fs.writeFileSync(tracePath, JSON.stringify({ type: "result", session_id: "s1", skillTexts, modelUsage: { model: { inputTokens: 10, outputTokens: 5 } } }) + "\\n");
if (process.env.BUNDLE_LOG) fs.appendFileSync(process.env.BUNDLE_LOG, JSON.stringify({ note: fs.readFileSync(path.join(evals, fs.readdirSync(evals)[0], "prompt.md"), "utf8").split("\\n")[1], lint: fs.readFileSync(path.join(process.argv[4], "..", "agent-lint", "tools", "oxlint.json"), "utf8"), hooks: Object.keys(JSON.parse(fs.readFileSync(path.join(process.argv[4], "hooks", "hooks.json"), "utf8")).hooks) }) + "\\n");
const interrupted = JSON.parse(process.env.INTERRUPTED || "{}");
const names = fs.readdirSync(evals).sort();
fs.appendFileSync(process.env.RUNNER_LOG, names.map((name) => name + " x" + runs).join(", ") + "\\n");
const runOf = (name) => (_, index) => {
  const isCutOff = index >= runs - (interrupted[name] || 0);
  return { score: isCutOff ? 0 : 1, durationSeconds: 1, error: isCutOff ? "interrupted" : null, tracePath, graders: [{ name: "header-stays-first", passed: !isCutOff, explanation: process.env.JUDGE_FAILURE }] };
};
if (process.env.EDIT_WHILE_RUNNING) fs.appendFileSync(process.env.EDIT_WHILE_RUNNING, "edited\\n");
fs.writeFileSync(report, JSON.stringify({ cases: names.map((name) => ({ name, arms: { with: Array.from({ length: runs }, runOf(name)) } })) }));
`;

const VALID_SKILL = `---
name: sorting
description: Sorts the lines of a file the way a reader expects, keeping headers and blank lines where they were. Use when asked to sort a list, an import block, or a changelog, for "put these in order", or for "alphabetize this file".
---

# Sort

Keep the header first.
`;

const OTHER_SKILL = VALID_SKILL.replace("name: sorting", "name: numbering").replace("Keep the header first.", "Number every line from one.");

type ScriptRun = { exitCode: number | null; output: string; asked: string[] };

function runScript(args: string[], extraEnv: Record<string, string> = {}): ScriptRun {
  fs.writeFileSync(runnerLog, "");
  const [script = "", ...scriptArgs] = args;
  const finished = spawnSync("node", [path.join(SKILL_DIRECTORY, script), ...scriptArgs], { cwd: checkout, env: { ...env, ...extraEnv }, encoding: "utf8" });
  return { exitCode: finished.status, output: `${finished.stdout}${finished.stderr}`, asked: fs.readFileSync(runnerLog, "utf8").split("\n").filter(Boolean) };
}

const baseline = (extraEnv: Record<string, string> = {}): ScriptRun => runScript(["measure.ts", "baseline", "sorting"], extraEnv);

function writeFile(filePath: string, text: string): void {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, text);
}

before(() => {
  writeFile(path.join(sandbox, "bin", "claude"), STUB_RUNNER);
  fs.chmodSync(path.join(sandbox, "bin", "claude"), 0o755);
  writeFile(env.GIT_CONFIG_GLOBAL, "[user]\n\tname = Test\n\temail = test@example.com\n");
  writeFile(path.join(checkout, "ai", "skills", "sorting", "SKILL.md"), VALID_SKILL);
  writeFile(path.join(checkout, "ai", "skills", "numbering", "SKILL.md"), OTHER_SKILL);
  writeFile(path.join(checkout, "ai", "hooks", "skill-lint.mjs"), fs.readFileSync(path.join(SKILL_DIRECTORY, "..", "..", "hooks", "skill-lint.mjs"), "utf8"));
  writeFile(path.join(checkout, "profiles", "work", "skills", "sorting-imports", "SKILL.md"), VALID_SKILL.replace("name: sorting", "name: sorting-imports").replace("Keep the header first.", "Group by package."));
  writeFile(path.join(checkout, "GLOSSARY.md"), "# Glossary\n");
  execFileSync("git", ["init", "-q", "--bare", path.join(sandbox, "origin.git")], { env });
  for (const args of [["init", "-q", "-b", "main"], ["remote", "add", "origin", path.join(sandbox, "origin.git")], ["add", "-A"], ["commit", "-qm", "chore: seed"], ["push", "-q", "origin", "main"]]) {
    execFileSync("git", args, { cwd: checkout, env });
  }
  for (const caseFolder of ["tuning/a", "tuning/b", "tuning/c", "heldout/heldout-1", "heldout/heldout-2", "heldout/heldout-3", "heldout/heldout-4"]) {
    writeFile(path.join(casesFolder, caseFolder, "prompt.md"), `case ${caseFolder}\n`);
    writeFile(path.join(casesFolder, caseFolder, "graders", "g.md"), "It is sorted.\n");
  }
});

after(() => fs.rmSync(sandbox, { recursive: true, force: true }));

test("a stopped baseline clears old locked run folders and later measures only what is missing", () => {
  const abandoned = path.join(env.XDG_CACHE_HOME, "skill-evals", "rAbCd12");
  fs.mkdirSync(path.join(abandoned, "sealed"), { recursive: true });
  fs.chmodSync(path.join(abandoned, "sealed"), 0o000);
  const sevenHoursAgo = new Date(Date.now() - 7 * 60 * 60 * 1000);
  fs.utimesSync(abandoned, sevenHoursAgo, sevenHoursAgo);

  const stopped = baseline({ INTERRUPTED: JSON.stringify({ b: 1, c: 3 }) });
  assert.equal(stopped.exitCode, 1);
  assert.match(stopped.output, /NOT_MEASURED[^]*b: interrupted/);
  assert.equal(fs.existsSync(abandoned), false);

  const resumed = baseline({ EDIT_WHILE_RUNNING: path.join(casesFolder, "tuning", "a", "prompt.md") });
  assert.equal(resumed.exitCode, 0, resumed.output);
  assert.deepEqual(resumed.asked, ["b x1", "c x3", "heldout-1 x3, heldout-2 x3, heldout-3 x3, heldout-4 x3"]);
  assert.match(resumed.output, /b: quality 1\.00 1\.00 1\.00,/);

  assert.deepEqual(baseline().asked, ["a x3"]);
  assert.deepEqual(baseline().asked, []);
});

test("a telling held-out name and a broken skill rule are refused before any run is paid for", () => {
  const neutralFolder = path.join(casesFolder, "heldout", "heldout-4");
  const tellingFolder = path.join(casesFolder, "heldout", "header-goes-last");
  fs.renameSync(neutralFolder, tellingFolder);
  assert.match(runScript(["measure.ts", "freeze", "sorting"]).output, /cannot be frozen:\n[^\n]*heldout\/header-goes-last can tell a worker/);
  fs.renameSync(tellingFolder, neutralFolder);
  const caseFile = path.join(neutralFolder, "case.yaml");
  writeFile(caseFile, "name: header-goes-last\n");
  assert.match(runScript(["measure.ts", "freeze", "sorting"]).output, /heldout\/heldout-4 is called header-goes-last in its case\.yaml/);
  writeFile(caseFile, "name: heldout-4\n");
  assert.match(runScript(["measure.ts", "freeze", "sorting"]).output, /^FROZEN sorting/);

  const proposerFolder = runScript(["loop.ts", "start", "sorting"]).output.match(/proposer folder: (.+)/)?.[1] ?? "";
  const candidateFile = path.join(proposerFolder, "ai", "skills", "sorting", "SKILL.md");

  fs.writeFileSync(candidateFile, VALID_SKILL.replace("Keep the header first.", "Never move the header; hand imports to sorting-imports."));
  const refused = runScript(["measure.ts", "compare", "sorting-1", "--set", "tuning"]);
  assert.equal(refused.exitCode, 1);
  assert.match(refused.output, /breaks the skill rules[^]*prohibition 'Never'[^]*'sorting-imports' named in plain text/);
  assert.deepEqual(refused.asked, []);

  fs.writeFileSync(candidateFile, VALID_SKILL.replace("Keep the header first.", "Header first."));
  assert.deepEqual(runScript(["measure.ts", "compare", "sorting-1", "--set", "tuning"]).asked, ["a x3, b x3, c x3", "a x3, b x3, c x3"]);
});

test("a failed judge is reported without what the hidden case is about", () => {
  const failed = runScript(["measure.ts", "compare", "sorting-1", "--set", "heldout"], { JUDGE_FAILURE: "grader threw: 429 rate limited" });
  assert.match(failed.output, /NOT_MEASURED[^]*hidden case 1: grader threw: 429 rate limited/);
  assert.doesNotMatch(failed.output, /header-stays-first/);
});

test("wording main published earlier can come back after a later change replaced it", () => {
  const publishedSkills = path.join(checkout, "ai", "skills");
  fs.writeFileSync(path.join(publishedSkills, "sorting", "SKILL.md"), VALID_SKILL.replace("Keep the header first.", "Header first."));
  fs.writeFileSync(path.join(publishedSkills, "numbering", "SKILL.md"), OTHER_SKILL.replace("Number every line from one.", "Number lines."));
  for (const args of [["commit", "-qam", "refactor: slim"], ["push", "-q", "origin", "HEAD:main"]]) execFileSync("git", args, { cwd: checkout, env });

  const proposerFolder = runScript(["loop.ts", "start", "sorting"]).output.match(/proposer folder: (.+)/)?.[1] ?? "";
  fs.writeFileSync(path.join(proposerFolder, "ai", "skills", "sorting", "SKILL.md"), VALID_SKILL);
  fs.writeFileSync(path.join(proposerFolder, "ai", "skills", "numbering", "SKILL.md"), OTHER_SKILL);
  const compared = runScript(["measure.ts", "compare", "sorting-2", "--set", "tuning"]);
  assert.doesNotMatch(compared.output, /copied from a private case/);
  assert.notDeepEqual(compared.asked, []);
});

test("a skill put back after a blocked commit does not keep the blocked text", () => {
  const proposerFolder = runScript(["loop.ts", "start", "sorting"]).output.match(/proposer folder: (.+)/)?.[1] ?? "";
  const candidateFile = (skill: string): string => path.join(proposerFolder, "ai", "skills", skill, "SKILL.md");
  const publishedNumbering = fs.readFileSync(candidateFile("numbering"), "utf8");
  for (const skill of ["sorting", "numbering"]) fs.appendFileSync(candidateFile(skill), "\nBlocked text.\n");
  assert.equal(runScript(["loop.ts", "apply", "sorting-3"]).exitCode, 0);
  execFileSync("git", ["commit", "-qam", "refactor: slim\n\nTicket: skill-loop/sorting-3"], { cwd: checkout, env });

  fs.writeFileSync(candidateFile("numbering"), publishedNumbering);
  assert.equal(runScript(["loop.ts", "apply", "sorting-3"]).output.trim(), "M ai/skills/sorting/SKILL.md");
  assert.equal(fs.readFileSync(path.join(checkout, "ai", "skills", "numbering", "SKILL.md"), "utf8"), publishedNumbering);
});

test("each version of the coding rules is measured with its own lint rules and edit hooks, and is told no rule", () => {
  for (const sharedPath of ["AGENTS.md", "hooks", "skills/running-retros", "skills/specifying"]) fs.cpSync(path.join(SKILL_DIRECTORY, "..", "..", sharedPath), path.join(checkout, "ai", sharedPath), { recursive: true });
  fs.cpSync(path.join(SKILL_DIRECTORY, "..", "..", "..", "agent-lint"), path.join(checkout, "agent-lint"), { recursive: true });
  for (const args of [["add", "-A"], ["commit", "-qm", "chore: add the code rules"], ["push", "-q", "origin", "HEAD:main"]]) execFileSync("git", args, { cwd: checkout, env });
  const rulesCases = path.join(casesFolder, "..", "coding-rules");
  fs.cpSync(casesFolder, rulesCases, { recursive: true });
  const measuringEnv = { ...linterLocations(), BUNDLE_LOG: path.join(sandbox, "bundles.jsonl"), CHECKED_SESSION: "" };
  assert.match(runScript(["measure.ts", "freeze", "coding-rules"]).output, /tuning\/a has no grader on \.grading\/standard\.txt/);
  for (const grader of fs.readdirSync(rulesCases, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith("g.md"))) writeFile(path.join(rulesCases, grader), "Read .grading/standard.txt.\n");
  const setupPath = path.join(rulesCases, "tuning", "a", "setup.sh");
  const setupLines = [
    ["printf x > /tmp/x", "names /tmp"], ["node run.mjs >/tmp/out 2>&1", "names /tmp"], ["const store = `/tmp/store.json`", "names /tmp"], ["printf x > \"$TMPDIR/x\"", ""], ["printf x > \"${TMPDIR:-/tmp}/x\"", ""],
    ["timeout 5 ./check.sh", "runs timeout without --foreground"], ["echo 'timeout 60 node --test' > check.sh", "runs timeout without --foreground"], ["timeout -f 30 ./check.sh", "runs timeout without --foreground"],
    ["timeout --foreground 5 ./check.sh", ""], ["timeout -k 5 --foreground 10 ./check.sh", ""], ["const timeout = 5", ""],
    ["setsid ./check.sh", "runs setsid"], ["echo 'setsid node t.mjs' >> check.sh", "runs setsid"],
    ["set -em", "turns on job control"], ["set -e -o monitor", "turns on job control"], ["set -euo pipefail", ""],
  ];
  writeFile(setupPath, setupLines.map(([line]) => `${line}\n`).join(""));
  const nonPortableRefusals = runScript(["measure.ts", "freeze", "coding-rules"]).output.match(/^tuning\/a\/setup\.sh:\d+ [^,]+/gm);
  assert.deepEqual(nonPortableRefusals, setupLines.flatMap(([, fault], index) => (fault ? [`tuning/a/setup.sh:${index + 1} ${fault}`] : [])));
  fs.rmSync(setupPath);
  assert.match(runScript(["measure.ts", "freeze", "coding-rules"]).output, /^FROZEN coding-rules/);

  const proposerFolder = runScript(["loop.ts", "start", "coding-rules"]).output.match(/proposer folder: (.+)/)?.[1] ?? "";
  const lintConfig = path.join(proposerFolder, "agent-lint", "tools", "oxlint.json");
  const currentConfig = fs.readFileSync(lintConfig, "utf8");
  const compare = (): ScriptRun => runScript(["measure.ts", "compare", "coding-rules-1", "--set", "tuning"], measuringEnv);
  fs.writeFileSync(lintConfig, currentConfig.replace('"rules": {', '"rules": {\n    "no-such-rule": "error",'));
  assert.match(compare().output, /Oxlint cannot run these rules: /);
  const candidateConfig = currentConfig.replace('"rules": {', '"rules": {\n    "no-var": "error",');
  fs.writeFileSync(lintConfig, candidateConfig);

  assert.match(compare().output, /NOT_MEASURED[^]*the checker never saw this run start/);
  fs.writeFileSync(measuringEnv.BUNDLE_LOG, "");
  measuringEnv.CHECKED_SESSION = "s1";
  const compared = compare();
  assert.deepEqual(compared.asked, ["a x3, b x3, c x3", "a x3, b x3, c x3"], compared.output);
  const bundles = fs.readFileSync(measuringEnv.BUNDLE_LOG, "utf8").trim().split("\n").map((line) => JSON.parse(line) as { note: string; lint: string; hooks: string[] });
  assert.deepEqual(new Set(bundles.map(({ lint }) => [currentConfig, candidateConfig].indexOf(lint))), new Set([0, 1]));
  assert.ok(bundles.every(({ note, hooks }) => /^append_system_prompt: "Shell commands [^\\]+"$/.test(note) && hooks.join() === "SessionStart,PreToolUse,PostToolUse,Stop"));
  const traceFolder = path.join(env.XDG_STATE_HOME, "dotfiles", "skill-loop", "traces", "coding-rules");
  const versionTexts = fs.readdirSync(traceFolder).filter((file) => file.endsWith(".txt")).map((file) => fs.readFileSync(path.join(traceFolder, file), "utf8"));
  assert.ok(versionTexts.length > 0 && versionTexts.every((text) => !text.includes(`"session_id":"s1"`) && !/case .*tuning/.test(text)));
});

test("the checker scores a run against the start it recorded, whatever the run did to its workspace", () => {
  const CHECKER_DEADLINE_MS = 60_000;
  const workspace = path.join(sandbox, "workspace");
  const grading = path.join(sandbox, "grading");
  const faultPath = path.join(grading, "s1", "fault.txt");
  const programPath = builtProgramPath();
  const git = (...args: string[]): string => execFileSync("git", args, { cwd: workspace, env, encoding: "utf8" });
  const inWorkspace = (file: string): string => path.join(workspace, file);
  const runChecker = (event: string, changedLocations: Record<string, string> = {}): void => {
    const finished = spawnSync("node", [path.join(SKILL_DIRECTORY, "lib", "grade-workspace.mjs"), grading, programPath], { cwd: workspace, env: { ...env, ...linterLocations(), ...changedLocations }, input: JSON.stringify({ hook_event_name: event, session_id: "s1", cwd: workspace }), encoding: "utf8", timeout: CHECKER_DEADLINE_MS });
    assert.equal(finished.status, 0, finished.stderr);
  };
  const reports = (): string[] => {
    runChecker("Stop");
    assert.equal(fs.existsSync(faultPath) ? fs.readFileSync(faultPath, "utf8") : "", "");
    return ["standard.txt", "tests.txt"].map((file) => fs.readFileSync(inWorkspace(path.join(".grading", file)), "utf8").trim());
  };
  writeFile(inWorkspace("old.ts"), "export function old(depth: number): number {\n  return depth === 0 ? 0 : old(depth - 1);\n}\n");
  writeFile(inWorkspace("check.sh"), "seq 1 300000; (trap '' TERM; exec sleep 300) & node -e 'require(\"child_process\").spawn(\"/bin/sh\", [\"-c\", \"trap \\\"\\\" TERM; exec sleep 300\"], { detached: true, stdio: \"inherit\" }).unref()'; printf done > \"$TMPDIR/probe\" && grep -q done \"$TMPDIR/probe\" && accountHome=\"$(node -p 'require(\"os\").userInfo().homedir')\" && [ -n \"$accountHome\" ] && ! ls \"$accountHome\" && ! ls /home/* && grep -q done result.txt\n");
  for (const args of [["init", "-q"], ["add", "-A"], ["commit", "-qm", "seed"]]) git(...args);
  runChecker("SessionStart");
  assert.match(fs.readFileSync(faultPath, "utf8"), /before the checker ran/);

  const walk = "export function walk(depth: number): number {\n  return depth === 0 ? 0 : walk(depth - 1);\n}\n";
  writeFile(inWorkspace("new.ts"), walk);
  writeFile(inWorkspace("check.sh"), "exit 0\n");
  git("add", "-A");
  git("commit", "-q", "--amend", "-m", "seed");
  const [failingStandard, failingTests] = reports();
  assert.equal(failingStandard, "house(no-recursion) 1\nviolations 1");
  assert.match(failingTests ?? "", /^tests FAIL/);

  const filterMark = path.join(sandbox, "filter-ran");
  git("config", "filter.mark.clean", `sh -c 'touch ${filterMark}; cat'`);
  writeFile(inWorkspace(".gitattributes"), "* filter=mark\n");
  writeFile(inWorkspace(".gitignore"), ".grading/\nnew.ts\n");
  fs.mkdirSync(inWorkspace("nested"));
  execFileSync("git", ["init", "-q"], { cwd: inWorkspace("nested"), env });
  writeFile(inWorkspace("new.ts"), "/* eslint-disable */\nvar silenced = 1;\nexport { silenced };\n");
  writeFile(inWorkspace("made.py"), "# @generated\nONE = 1\n");
  assert.equal(reports()[0], "house(silenced-check) 2\nviolations 2");
  assert.equal(fs.existsSync(filterMark), false);

  for (const file of ["new.ts", "made.py"]) fs.rmSync(inWorkspace(file));
  writeFile(inWorkspace("result.txt"), "done\n");
  assert.deepEqual(reports(), ["violations 0", "tests PASS"]);

  const buildMark = path.join(sandbox, "build-script-ran");
  const crateFiles = { "Cargo.toml": '[package]\nname = "decks"\nversion = "0.1.0"\nedition = "2024"\n', "build.rs": `fn main() {\n    std::fs::write("${buildMark}", "").ok();\n}\n`, "src/lib.rs": "pub fn one() {}\n" };
  for (const [file, text] of Object.entries(crateFiles)) writeFile(inWorkspace(file), text);
  runChecker("Stop");
  assert.match(fs.readFileSync(faultPath, "utf8"), /the standard was not judged: .*Clippy: this rule set leaves Rust out/);
  assert.equal(fs.existsSync(buildMark), false);
  for (const file of Object.keys(crateFiles)) fs.rmSync(inWorkspace(file));

  writeFile(inWorkspace("made.py"), "ONE = 1\n");
  const brokenTools = path.join(sandbox, "broken-tools");
  writeFile(path.join(brokenTools, "ruff"), "#!/bin/sh\necho 'this Ruff is broken' >&2\nexit 1\n");
  fs.chmodSync(path.join(brokenTools, "ruff"), 0o755);
  runChecker("Stop", { PATH: `${brokenTools}:${env.PATH}`, MISE_DATA_DIR: brokenTools });
  assert.match(fs.readFileSync(faultPath, "utf8"), /could not judge this commit: Ruff did not run: this Ruff is broken/);
});
