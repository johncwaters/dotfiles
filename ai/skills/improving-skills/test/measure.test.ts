import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const MEASURE_SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "measure.ts");
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "skill-measure-test-"));
const checkout = path.join(sandbox, "checkout");
const runnerLog = path.join(sandbox, "runner.log");
const tuningCases = path.join(sandbox, "state", "dotfiles", "skill-loop", "cases", "alpha", "tuning");
const env = {
  ...process.env, HOME: sandbox, XDG_STATE_HOME: path.join(sandbox, "state"), XDG_CACHE_HOME: path.join(sandbox, "cache"),
  GIT_CONFIG_GLOBAL: path.join(sandbox, "gitconfig"), PATH: `${path.join(sandbox, "bin")}:${process.env.PATH}`, RUNNER_LOG: runnerLog, SKILL_LOOP_FEWEST_FREE_BYTES: "0",
};
const STUB_RUNNER = `#!/usr/bin/env node
const fs = require("fs"), path = require("path");
const valueAfter = (flag) => process.argv[process.argv.indexOf(flag) + 1];
const evals = path.join(process.argv[4], "evals"), runs = Number(valueAfter("--runs")), report = valueAfter("--json");
const tracePath = path.join(path.dirname(report), "trace.jsonl");
fs.writeFileSync(tracePath, JSON.stringify({ type: "result", modelUsage: { model: { inputTokens: 10, outputTokens: 5 } } }) + "\\n");
const interrupted = JSON.parse(process.env.INTERRUPTED || "{}");
const names = fs.readdirSync(evals).sort();
fs.appendFileSync(process.env.RUNNER_LOG, names.map((name) => name + " x" + runs).join(", ") + "\\n");
const runOf = (name) => (_, index) => {
  const isCutOff = index >= runs - (interrupted[name] || 0);
  return { score: isCutOff ? 0 : 1, durationSeconds: 1, error: isCutOff ? "interrupted" : null, tracePath, graders: [{ name: "g", passed: !isCutOff }] };
};
if (process.env.EDIT_WHILE_RUNNING) fs.appendFileSync(process.env.EDIT_WHILE_RUNNING, "edited\\n");
fs.writeFileSync(report, JSON.stringify({ cases: names.map((name) => ({ name, arms: { with: Array.from({ length: runs }, runOf(name)) } })) }));
`;

function baseline(extraEnv: Record<string, string> = {}): { exitCode: number | null; output: string; asked: string[] } {
  fs.writeFileSync(runnerLog, "");
  const measured = spawnSync("node", [MEASURE_SCRIPT, "baseline", "alpha"], { cwd: checkout, env: { ...env, ...extraEnv }, encoding: "utf8" });
  return { exitCode: measured.status, output: `${measured.stdout}${measured.stderr}`, asked: fs.readFileSync(runnerLog, "utf8").split("\n").filter(Boolean) };
}

function writeFile(filePath: string, text: string): void {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, text);
}

before(() => {
  writeFile(path.join(sandbox, "bin", "claude"), STUB_RUNNER);
  fs.chmodSync(path.join(sandbox, "bin", "claude"), 0o755);
  writeFile(env.GIT_CONFIG_GLOBAL, "[user]\n\tname = Test\n\temail = test@example.com\n");
  writeFile(path.join(checkout, "ai", "skills", "alpha", "SKILL.md"), "# Alpha\n");
  writeFile(path.join(checkout, "GLOSSARY.md"), "# Glossary\n");
  for (const args of [["init", "-q"], ["add", "-A"], ["commit", "-qm", "chore: seed"]]) execFileSync("git", args, { cwd: checkout, env });
  for (const caseName of ["a", "b", "c"]) writeFile(path.join(tuningCases, caseName, "prompt.md"), `case ${caseName}\n`);
  writeFile(path.join(tuningCases, "..", "heldout", "d", "prompt.md"), "case d\n");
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

  const resumed = baseline({ EDIT_WHILE_RUNNING: path.join(tuningCases, "a", "prompt.md") });
  assert.equal(resumed.exitCode, 0, resumed.output);
  assert.deepEqual(resumed.asked, ["b x1", "c x3", "d x3"]);
  assert.match(resumed.output, /b: quality 1\.00 1\.00 1\.00,/);

  assert.deepEqual(baseline().asked, ["a x3"]);
  assert.deepEqual(baseline().asked, []);
});
