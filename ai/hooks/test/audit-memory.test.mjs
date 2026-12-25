import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { HOOKS_DIRECTORY } from "./harness.mjs";

const JUDGE_BY_NOTE_TEXT = `#!/usr/bin/env node
const fs = require("node:fs");
if (fs.existsSync(process.env.HOME + "/is-judge-down")) process.exit(1);
const prompt = fs.readFileSync(0, "utf8");
fs.appendFileSync(process.env.HOME + "/prompts.txt", prompt);
if (prompt.includes("stops the audit")) process.kill(process.ppid);
const notes = [...prompt.matchAll(/<note-(\\w+) name="([^"]+)">\\n([\\s\\S]*?)\\n<\\/note-\\1>/g)].map(([, , name, text]) => {
  const [, verdict = "KEEP", duplicateOf = ""] = text.match(/judged (\\w+)(?: like (\\S+))?/) ?? [];
  return { name, verdict, rule: "Never self-approve", duplicateOf, reason: "Because." };
});
console.log(JSON.stringify({ structured_output: { notes } }));
`;

function homeWithNotes(testContext, noteTexts) {
  const home = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "audit-memory-")));
  testContext.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const project = path.join(home, "my-decks");
  const projectSlug = project.replace(/[^A-Za-z0-9]/g, "-");
  const memoryFolder = path.join(home, ".claude", "projects", projectSlug, "memory");
  fs.mkdirSync(memoryFolder, { recursive: true });
  fs.mkdirSync(project);
  fs.writeFileSync(path.join(project, "AGENTS.md"), "Decks hold sixty cards.\n");
  fs.writeFileSync(path.join(home, "claude"), JUDGE_BY_NOTE_TEXT, { mode: 0o755 });
  for (const [noteName, text] of Object.entries(noteTexts)) fs.writeFileSync(path.join(memoryFolder, noteName), text);
  fs.writeFileSync(path.join(memoryFolder, "MEMORY.md"), Object.keys(noteTexts).map((noteName) => `- [Note](${noteName})\n`).join(""));
  const audit = (hookArguments, payload = {}) => spawnSync(process.execPath, [path.join(HOOKS_DIRECTORY, "audit-memory.mjs"), ...hookArguments], {
    encoding: "utf8",
    env: { ...process.env, HOME: home, CLAUDE_CONFIG_DIR: "", XDG_STATE_HOME: path.join(home, "state"), PATH: `${home}:${process.env.PATH}` },
    input: JSON.stringify({ hook_event_name: "SessionStart", cwd: project, ...payload }),
  });
  return { home, project, projectSlug, memoryFolder, audit, readIndex: () => fs.readFileSync(path.join(memoryFolder, "MEMORY.md"), "utf8") };
}

const restoreCommandIn = (reminder, noteName) => reminder.match(new RegExp(`audit-memory\\.mjs restore ([\\w-]+/[0-9a-f]{16}-${noteName})`))?.[1];

test("the audit archives a bad note with its index line, and a restored note comes back whole and stays", (testContext) => {
  const { home, memoryFolder, audit, readIndex } = homeWithNotes(testContext, { "skip.md": "judged CONTRADICTS", "port.md": "Port 8010.", "twin-a.md": "judged DUPLICATE like twin-b.md", "twin-b.md": "judged DUPLICATE like twin-a.md", "vague.md": "judged DUPLICATE like nothing" });
  assert.equal(audit(["run"]).status, 0);
  assert.deepEqual(fs.readdirSync(memoryFolder).sort(), ["MEMORY.md", "port.md", "twin-b.md", "vague.md"]);
  assert.equal(readIndex(), "- [Note](port.md)\n- [Note](twin-b.md)\n- [Note](vague.md)\n");
  assert.match(fs.readFileSync(path.join(home, "prompts.txt"), "utf8"), /Decks hold sixty cards/);
  const restoreTarget = restoreCommandIn(audit([]).stdout, "skip.md");
  fs.writeFileSync(path.join(memoryFolder, "skip.md"), "Port 8020.");
  assert.equal(audit(["run"]).status, 0);
  fs.rmSync(path.join(memoryFolder, "skip.md"));
  assert.equal(audit(["restore", restoreTarget]).status, 0);
  assert.equal(audit(["run"]).status, 0);
  assert.equal(fs.readFileSync(path.join(memoryFolder, "skip.md"), "utf8"), "judged CONTRADICTS");
  assert.match(readIndex(), /\(skip\.md\)/);
});

test("the carbon unit's own guidance, the index, the shared memory, and a name no shell can take are reported and nothing moves", (testContext) => {
  const guidance = "---\nmetadata:\n  type: feedback\n---\n";
  const { home, project, memoryFolder, audit } = homeWithNotes(testContext, { "said.md": `${guidance}judged CONTRADICTS`, "old-said.md": `${guidance}judged STALE`, "x; touch y #.md": "judged STALE" });
  fs.mkdirSync(path.join(home, ".glimmervoid"));
  const sharedMemory = JSON.stringify({ version: 1, entries: [{ key: "old-plan", projectPath: project, text: "judged STALE" }] });
  fs.writeFileSync(path.join(home, ".glimmervoid", "memory.json"), sharedMemory);
  fs.appendFileSync(path.join(memoryFolder, "MEMORY.md"), "judged STALE\n");
  const noteNames = fs.readdirSync(memoryFolder);
  assert.equal(audit(["run"]).status, 0);
  assert.deepEqual(fs.readdirSync(memoryFolder), noteNames);
  assert.equal(fs.readFileSync(path.join(home, ".glimmervoid", "memory.json"), "utf8"), sharedMemory);
  const reminder = audit([]).stdout;
  for (const reported of [/said\.md.*Never self-approve/, /old-said\.md.*STALE/, /touch y.*STALE/, /MEMORY\.md.*STALE/, /shared:old-plan.*STALE/]) assert.match(reminder, reported);
  assert.doesNotMatch(reminder, /restore/);
});

test("notes wait for the next night while no judge answers, and an unchanged note is only compared with", (testContext) => {
  const { home, memoryFolder, audit } = homeWithNotes(testContext, { "skip.md": "judged CONTRADICTS", "port.md": "Port 8010." });
  fs.writeFileSync(path.join(home, "is-judge-down"), "");
  assert.equal(audit(["run"]).status, 3);
  assert.ok(fs.existsSync(path.join(memoryFolder, "skip.md")));
  fs.rmSync(path.join(home, "is-judge-down"));
  assert.equal(audit(["run"]).status, 0);
  assert.equal(fs.existsSync(path.join(memoryFolder, "skip.md")), false);
  fs.rmSync(path.join(home, "prompts.txt"));
  assert.equal(audit(["run"]).status, 0);
  assert.equal(fs.existsSync(path.join(home, "prompts.txt")), false);
  fs.writeFileSync(path.join(memoryFolder, "port-copy.md"), "Port 8010.");
  assert.equal(audit(["run"]).status, 0);
  assert.match(fs.readFileSync(path.join(home, "prompts.txt"), "utf8"), /<other-\w+ name="port\.md">[\s\S]*<note-\w+ name="port-copy\.md">/);
});

test("a note archived before the audit was stopped can be restored, and an unreadable note stops nothing", (testContext) => {
  const laterNotes = Object.fromEntries(Array.from({ length: 10 }, (_unused, index) => [`later-${index}.md`, `Port 80${index}0.`]));
  const { memoryFolder, audit } = homeWithNotes(testContext, { "a-skip.md": "judged STALE", ...laterNotes, "later-9.md": "This note stops the audit." });
  fs.mkdirSync(path.join(memoryFolder, "folder.md"));
  assert.equal(audit(["run"]).signal, "SIGTERM");
  fs.writeFileSync(path.join(memoryFolder, "later-9.md"), "Port 8090.");
  assert.equal(audit(["run"]).status, 3);
  assert.equal(fs.existsSync(path.join(memoryFolder, "a-skip.md")), false);
  assert.equal(audit(["restore", restoreCommandIn(audit([]).stdout, "a-skip.md")]).status, 0);
  assert.equal(fs.readFileSync(path.join(memoryFolder, "a-skip.md"), "utf8"), "judged STALE");
});
