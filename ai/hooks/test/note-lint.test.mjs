import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { after, test } from "node:test";
import { makeOwnedRepository, runHook } from "./harness.mjs";

const ownedRepository = makeOwnedRepository("note-lint-");
const savePath = path.join(ownedRepository, "save.ts");
const committedCode = "async function load(): Promise<void> {}\nload();\n";
fs.writeFileSync(path.join(ownedRepository, "tsconfig.json"), JSON.stringify({ compilerOptions: { strict: true, module: "nodenext" } }));
fs.writeFileSync(savePath, committedCode);
spawnSync("git", ["-C", ownedRepository, "add", "-A"]);
spawnSync("git", ["-C", ownedRepository, "-c", "user.name=Carbon", "-c", "user.email=carbon@example.com", "-c", "commit.gpgsign=false", "commit", "-qm", "start"]);
fs.appendFileSync(savePath, "void load();\n");
after(() => fs.rmSync(ownedRepository, { recursive: true, force: true }));

const claudeEdit = { hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: savePath }, cwd: ownedRepository };

function noteAfter(payload, hookArguments, environment) {
  const hookProcess = runHook("note-lint.mjs", payload, environment, ownedRepository, hookArguments);
  assert.equal(hookProcess.status, 0, hookProcess.stderr);
  return hookProcess.stdout ? JSON.parse(hookProcess.stdout) : null;
}

test("each agent sees the lint problems on the lines it changed, and only those", () => {
  const codexPatch = { ...claudeEdit, tool_name: "apply_patch", tool_input: { command: "*** Begin Patch\n*** Update File: save.ts\n@@\n+void load();\n*** End Patch" } };
  for (const [payload, hookArguments] of [[claudeEdit, []], [codexPatch, ["--agent=codex"]]]) {
    const { hookEventName, additionalContext } = noteAfter(payload, hookArguments).hookSpecificOutput;
    assert.equal(hookEventName, "PostToolUse");
    assert.match(additionalContext, /the edit is saved:\n {2}save\.ts:3 typescript\(no-floating-promises\)[^\n]*\nThe review stamp refuses/);
  }
  const outsidePath = path.join(fs.mkdtempSync(`${ownedRepository}-outside-`), "x.ts");
  fs.writeFileSync(outsidePath, "export const limit = 1;\n");
  fs.writeFileSync(path.join(ownedRepository, "moved.ts"), fs.readFileSync(savePath));
  const movingPatch = { ...codexPatch, tool_input: { command: `*** Begin Patch\n*** Add File: ${outsidePath}\n+export const limit = 1;\n*** Update File: save.ts\n*** Move to: moved.ts\n@@\n+void load();\n*** End Patch` } };
  assert.deepEqual(noteAfter(movingPatch, ["--agent=codex"]).hookSpecificOutput.additionalContext.match(/moved\.ts:\d+/g), ["moved.ts:3"]);
  const agyEdit = { hookEventName: "PostToolUse", cwd: ownedRepository, result: "File updated.", error: "", toolCall: { name: "edit_file", args: { Path: savePath } } };
  assert.match(noteAfter(agyEdit, ["--agent=agy"]).overwriteResult, /^File updated\.\n\nLint notes[^]*save\.ts:3 /);
  assert.deepEqual(noteAfter({ ...agyEdit, result: undefined }, ["--agent=agy"]), {});
});

test("a foreign repo gets the note as advice, and a clean edit gets none", () => {
  const emptyListPath = path.join(ownedRepository, "no-owned-repos.txt");
  fs.writeFileSync(emptyListPath, "");
  assert.match(noteAfter(claudeEdit, [], { DOTFILES_OWNED_REPOS_FILE: emptyListPath }).hookSpecificOutput.additionalContext, /Strong advice/);
  const cleanPath = path.join(ownedRepository, "clean.ts");
  fs.writeFileSync(cleanPath, "export const limit = 1;\n");
  assert.equal(noteAfter({ ...claudeEdit, tool_input: { file_path: cleanPath } }), null);
});
