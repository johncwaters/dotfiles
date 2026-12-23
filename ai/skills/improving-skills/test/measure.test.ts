import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const SKILL_DIRECTORY = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "skill-measure-test-"));
const checkout = path.join(sandbox, "checkout");
const runnerLog = path.join(sandbox, "runner.log");
const casesFolder = path.join(sandbox, "state", "dotfiles", "skill-loop", "cases", "sorting");
const env = {
  ...process.env, HOME: sandbox, XDG_STATE_HOME: path.join(sandbox, "state"), XDG_CACHE_HOME: path.join(sandbox, "cache"),
  GIT_CONFIG_GLOBAL: path.join(sandbox, "gitconfig"), PATH: `${path.join(sandbox, "bin")}:${process.env.PATH}`, RUNNER_LOG: runnerLog, SKILL_LOOP_FEWEST_FREE_BYTES: "0",
};
const STUB_RUNNER = `#!/usr/bin/env node
const fs = require("fs"), path = require("path");
const valueAfter = (flag) => process.argv[process.argv.indexOf(flag) + 1];
const evals = path.join(process.argv[4], "evals"), runs = Number(valueAfter("--runs")), report = valueAfter("--json");
const tracePath = path.join(path.dirname(report), "trace.jsonl");
const skillTexts = ["sorting", "numbering"].map((name) => fs.readFileSync(path.join(process.argv[4], "skills", name, "SKILL.md"), "utf8"));
fs.writeFileSync(tracePath, JSON.stringify({ type: "result", skillTexts, modelUsage: { model: { inputTokens: 10, outputTokens: 5 } } }) + "\\n");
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
