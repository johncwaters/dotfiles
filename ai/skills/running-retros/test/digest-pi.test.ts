import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import type { SessionDigest } from "../lib/digest.ts";

const scriptPath = path.join(import.meta.dirname, "../digest.ts");
const piDir = fs.mkdtempSync(path.join(os.tmpdir(), "retro-pi-dir-"));

test("CLI digests a pi session found by id, by path, and by --since, counting refused calls as hook denials", () => {
  const sessionId = "01a2ccac-72e3-7759-b7ed-5e5259a100c4";
  const folder = path.join(piDir, "--repo-work--");
  fs.mkdirSync(folder, { recursive: true });
  const sessionPath = path.join(folder, `2026-12-31T10-00-00-000Z_${sessionId}.jsonl`);
  const message = (second: string, body: object) => ({ type: "message", id: second, timestamp: `2026-12-31T10:00:${second}.000Z`, message: body });
  const calls = (second: string, ...toolCalls: { id: string; name: string; arguments: object }[]) =>
    message(second, { role: "assistant", content: toolCalls.map((call) => ({ type: "toolCall", ...call })) });
  const toolOutcome = (second: string, toolCallId: string, toolName: string, text: string, isError = false) =>
    message(second, { role: "toolResult", toolCallId, toolName, content: [{ type: "text", text }], isError });
  const lines = [
    { type: "session", version: 3, id: sessionId, timestamp: "2026-12-31T10:00:00.000Z", cwd: "/repo/work" },
    message("01", { role: "user", content: [{ type: "text", text: "Fix the export" }] }),
    calls("02", { id: "edit-1", name: "edit", arguments: { path: "src/a.ts", edits: [{ oldText: "a", newText: "b" }] } }),
    toolOutcome("03", "edit-1", "edit", "PreToolUse:MultiEdit hook error: run /specifying first", true),
    calls("04", { id: "bash-1", name: "bash", arguments: { command: "npm test" } }),
    toolOutcome("24", "bash-1", "bash", "not ok 3\n\nCommand exited with code 1", true),
    calls("25", { id: "bash-2", name: "bash", arguments: { command: "which chromium" } }, { id: "write-1", name: "write", arguments: { path: "src/b.ts", content: "b" } }),
    toolOutcome("26", "bash-2", "bash", "(no output)\n\nCommand exited with code 1", true),
    toolOutcome("26", "write-1", "write", "Wrote 1 byte"),
    { type: "compaction", id: "27", timestamp: "2026-12-31T10:00:27.000Z", summary: "so far" },
    message("28", { role: "user", content: [{ type: "text", text: '<skill name="landing" location="/s/landing/SKILL.md">\nBody\n</skill>\n\nland it' }] }),
  ];
  fs.writeFileSync(sessionPath, `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`, "utf8");
  const runDigest = (...commandArguments: string[]): unknown => {
    const run = spawnSync(process.execPath, [scriptPath, ...commandArguments, "--no-git"], { encoding: "utf8", timeout: 5000 });
    assert.equal(run.status, 0, run.stderr);
    return JSON.parse(run.stdout);
  };
  const byId = runDigest(sessionId, "--pi-dir", piDir) as SessionDigest;
  assert.equal(byId.sessionId, sessionId);
  assert.equal(byId.cwd, "/repo/work");
  assert.equal(byId.promptCount, 2);
  assert.deepEqual(byId.prompts.map((prompt) => prompt.excerpt), ["land it"]);
  assert.deepEqual(byId.editedFiles, ["/repo/work/src/b.ts"]);
  assert.deepEqual(byId.slowCommands, [{ line: 6, command: "npm test", durationMs: 20000 }]);
  assert.deepEqual(byId.incidents.map((incident) => [incident.kind, incident.line]), [["hook-denial", 4], ["tool-error", 6], ["compaction", 10]]);
  assert.deepEqual(runDigest(sessionPath), byId);
  assert.deepEqual(runDigest("--since", "2026-12-01", "--pi-dir", piDir), [byId]);
  assert.deepEqual(runDigest("--since", "2099-01-01", "--pi-dir", piDir), []);
  fs.rmSync(piDir, { recursive: true, force: true });
});
