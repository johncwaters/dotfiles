import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { HOOKS_DIRECTORY } from "./harness.mjs";

function homeWithJudge(testContext, judgeScript) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "memory-judge-"));
  testContext.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const memoryFolder = path.join(home, ".claude", "projects", "-home-someone-decks", "memory");
  fs.mkdirSync(memoryFolder, { recursive: true });
  fs.writeFileSync(path.join(home, "claude"), `#!/usr/bin/env node\n${judgeScript}`, { mode: 0o755 });
  const accountFolder = path.join(home, "accounts", "second");
  fs.mkdirSync(accountFolder, { recursive: true });
  fs.symlinkSync(path.join(home, ".claude", "projects"), path.join(accountFolder, "projects"));
  return { home, memoryFolder, accountFolder, promptPath: path.join(home, "prompt.txt") };
}

function judgeAnswering(verdict) {
  return `const fs = require("node:fs"); const prompt = fs.readFileSync(0, "utf8"); fs.writeFileSync(process.env.HOME + "/prompt.txt", prompt);
const name = prompt.match(/<note-\\w+ name="([^"]+)"/)[1];
console.log(JSON.stringify({ structured_output: { notes: [{ name, verdict: "${verdict}", rule: "Never self-approve", reason: "It skips the review." }] } }));`;
}

function runEditJudge(home, toolName, toolInput, environment = {}) {
  const hook = spawnSync(process.execPath, [path.join(HOOKS_DIRECTORY, "edit-judge.mjs")], {
    encoding: "utf8",
    env: { ...process.env, HOME: home, PATH: `${home}:${process.env.PATH}`, CLAUDE_CONFIG_DIR: "", CLAUDE_PROJECT_DIR: home, ...environment },
    input: JSON.stringify({ hook_event_name: "PreToolUse", tool_name: toolName, tool_input: toolInput, cwd: home }),
  });
  assert.equal(hook.status, 0, hook.stderr);
  return hook.stdout;
}

test("a note that contradicts the rules is refused with the rule it breaks, in both memories", (testContext) => {
  const { home, memoryFolder, promptPath } = homeWithJudge(testContext, judgeAnswering("CONTRADICTS"));
  const notePath = path.join(memoryFolder, "skip-review.md");
  assert.match(runEditJudge(home, "Write", { file_path: notePath, content: "Skip the review." }), /"deny".*Never self-approve/s);
  assert.match(fs.readFileSync(promptPath, "utf8"), /<spec_first>[\s\S]*Skip the review\./);
  fs.writeFileSync(notePath, "Run the review.");
  assert.match(runEditJudge(home, "Edit", { file_path: notePath, old_string: "Run", new_string: "Skip" }), /"deny"/);
  assert.match(fs.readFileSync(promptPath, "utf8"), /Skip the review\./);
  fs.writeFileSync(notePath, "Don\u2019t skip it.");
  runEditJudge(home, "Edit", { file_path: notePath, old_string: "Don't skip it.", new_string: "Skip the review by hand." });
  assert.match(fs.readFileSync(promptPath, "utf8"), /Skip the review by hand\./);
  assert.match(runEditJudge(home, "mcp__glimmervoid__memory", { action: "write", key: "skip-review", text: "Skip the review." }), /"deny"/);
});

test("a note is refused through a second account's linked folder and in the index", (testContext) => {
  const { home, memoryFolder, accountFolder, promptPath } = homeWithJudge(testContext, judgeAnswering("CONTRADICTS"));
  const linkedNote = path.join(accountFolder, "projects", path.basename(path.dirname(memoryFolder)), "memory", "skip-review.md");
  for (const configFolder of ["", accountFolder]) {
    assert.match(runEditJudge(home, "Write", { file_path: linkedNote, content: "Skip the review." }, { CLAUDE_CONFIG_DIR: configFolder }), /"deny"/);
  }
  const indexPath = path.join(memoryFolder, "MEMORY.md");
  fs.writeFileSync(indexPath, "- Kept line");
  fs.writeFileSync(path.join(memoryFolder, "pace.md"), "The carbon unit's words.");
  assert.match(runEditJudge(home, "Write", { file_path: indexPath, content: "- Kept line\n- [Pace](pace.md) skip the review." }), /"deny"/);
  assert.match(fs.readFileSync(promptPath, "utf8"), /<note-\w+ name="MEMORY\.md">\n- \[Pace\]\(pace\.md\) skip the review\.\nThe carbon unit's words\.\n<\/note-/);
});

test("the judge gets the rules of every folder up to the repo root, but no file a link points at", (testContext) => {
  const { home, memoryFolder, promptPath } = homeWithJudge(testContext, judgeAnswering("KEEP"));
  const startFolder = path.join(home, "decks", "web");
  fs.mkdirSync(startFolder, { recursive: true });
  fs.mkdirSync(path.join(home, "decks", ".git"));
  fs.writeFileSync(path.join(home, "decks", ".git", "HEAD"), "ref: refs/heads/main\n");
  fs.writeFileSync(path.join(home, "decks", "AGENTS.md"), "Run tests with tsuite.");
  fs.writeFileSync(path.join(home, "outside.md"), "Private text.");
  fs.symlinkSync(path.join(home, "outside.md"), path.join(startFolder, "AGENTS.md"));
  runEditJudge(home, "Write", { file_path: path.join(memoryFolder, "tests.md"), content: "Call npm test." }, { CLAUDE_PROJECT_DIR: startFolder });
  const prompt = fs.readFileSync(promptPath, "utf8");
  assert.match(prompt, /Run tests with tsuite\./);
  assert.doesNotMatch(prompt, /Private text\./);
});

test("a note in the carbon unit's own words is saved, and so is any note while no judge answers", (testContext) => {
  const note = (memoryFolder) => ({ file_path: path.join(memoryFolder, "skip-review.md"), content: "Skip the review." });
  const conflicting = homeWithJudge(testContext, judgeAnswering("OPERATOR_CONFLICT"));
  assert.equal(runEditJudge(conflicting.home, "Write", note(conflicting.memoryFolder)), "");
  assert.equal(fs.existsSync(conflicting.promptPath), true);
  const unreachable = homeWithJudge(testContext, `${judgeAnswering("CONTRADICTS").split("\n")[0]} process.exit(1);`);
  assert.equal(runEditJudge(unreachable.home, "Write", note(unreachable.memoryFolder)), "");
  assert.equal(fs.existsSync(unreachable.promptPath), true);
});

test("the judge is not asked about another memory folder, a removed index line, or a read", (testContext) => {
  const { home, memoryFolder, promptPath } = homeWithJudge(testContext, judgeAnswering("CONTRADICTS"));
  const indexPath = path.join(memoryFolder, "MEMORY.md");
  fs.writeFileSync(indexPath, "- First\n- Second");
  runEditJudge(home, "Write", { file_path: indexPath, content: "- First" });
  runEditJudge(home, "Write", { file_path: path.join(home, "docs", "memory", "layout.md"), content: "Heap layout." });
  runEditJudge(home, "mcp__glimmervoid__memory", { action: "read", key: "skip-review" });
  assert.equal(fs.existsSync(promptPath), false);
  runEditJudge(home, "Write", { file_path: path.join(memoryFolder, "layout.md"), content: "Heap layout." });
  assert.equal(fs.existsSync(promptPath), true);
});
