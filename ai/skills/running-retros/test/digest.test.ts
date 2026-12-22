import { deepEqual, equal, ok } from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { codexRolloutLines } from "../../../hooks/test/harness.mjs";
import type { SessionDigest } from "../lib/digest.ts";

const scriptPath = join(import.meta.dirname, "../digest.ts");
const fixturesDir = join(import.meta.dirname, "fixtures");
const fixturePath = join(fixturesDir, "synthetic-project/synthetic-session.jsonl");

test("CLI collects only touched spec graphs, deduplicates expanded paths, counts no rework for a gate run after a landing, drops recovered hook denials and lookup misses, and lists edited files and slow lone foreground commands that ran", (context) => {
  const transcriptDirectory = mkdtempSync(join(tmpdir(), "retro-digest-"));
  context.after(() => rmSync(transcriptDirectory, { recursive: true, force: true }));
  const livePath = join(homedir(), ".agents/specs/dotfiles/session-spec.json");
  const archivePath = join(homedir(), ".claude/spec-archive/dotfiles/session-spec.built.2026-10-20.json");
  const transcriptPath = join(transcriptDirectory, "spec-session.jsonl");
  const toolUses = [
    { name: "Read", input: { file_path: livePath } },
    { name: "Write", input: { file_path: livePath.replace("session-spec", "written-spec") } },
    { name: "Edit", input: { file_path: archivePath } },
    { name: "Write", input: { file_path: `${livePath.slice(0, -5)}.intent.json` } },
    { name: "Edit", input: { file_path: join(transcriptDirectory, "unrelated.json") } },
    { name: "Bash", input: { command: `node ~/.claude/skills/specifying/render.ts ${livePath} tree` } },
    { name: "Bash", input: { command: 'node ~/.claude/skills/specifying/validate.ts "~/.agents/specs/dotfiles/session-spec.json" && node ~/.claude/skills/specifying/cut.ts ~/.agents/specs/dotfiles/session-spec.json' } },
    { name: "Bash", input: { command: `node ~/.claude/skills/specifying/archive.ts '${archivePath}' built` } },
    { name: "Bash", input: { command: `node ~/.claude/skills/specifying/cut.ts '${livePath.slice(0, -5)}.intent.json'` } },
  ];
  const gateRunsAroundALanding = [
    { type: "assistant", message: { content: [{ type: "tool_use", id: "gate-1", name: "Skill", input: { skill: "gating-reviews" } }, { type: "tool_use", id: "land-1", name: "Bash", input: { command: "node ~/.claude/skills/landing/land.ts" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "land-1", content: '{"outcome":"COMMITTED","commit":"abc"}' }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "gate-2", name: "Skill", input: { skill: "gating-reviews" } }] } },
  ];
  const setupWorkingResults = [
    { type: "assistant", message: { content: [{ type: "tool_use", id: "denied-edit", name: "Edit", input: { file_path: "/repo/row.css" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "denied-edit", is_error: true, content: "PreToolUse:Edit hook error: [spec-gate] run /specifying first" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "retried-edit", name: "Edit", input: { file_path: "/repo/row.css" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "retried-edit", content: "The file has been updated" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "which-miss", name: "Bash", input: { command: "ls ~/.cache; which chromium google-chrome 2>/dev/null" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "which-miss", is_error: true, content: "Exit code 1\nms-playwright" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "test-then-grep", name: "Bash", input: { command: "npm test && grep -c PASS out.log" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "test-then-grep", is_error: true, content: "Exit code 1\nnpm ERR! Test failed" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "grep-line-then-test", name: "Bash", input: { command: "grep -q foo package.json\nnpm test" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "grep-line-then-test", is_error: true, content: "Exit code 1\nnot ok 3" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "denied-agent", name: "Agent", input: { prompt: "review" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "denied-agent", is_error: true, content: "PreToolUse:Agent hook error: model must be set" }] } },
    { type: "assistant", message: { content: [{ type: "tool_use", id: "other-agent", name: "Agent", input: { prompt: "research", model: "opus" } }] } },
    { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "other-agent", content: "done" }] } },
  ];
  const bashTurn = (messageId: string, timestamp: string, calls: { id: string; command: string; run_in_background?: boolean }[]) => ({
    type: "assistant", timestamp, message: { id: messageId, content: calls.map(({ id, ...input }) => ({ type: "tool_use", id, name: "Bash", input })) },
  });
  const bashResult = (timestamp: string, toolUseId: string, content: string, isError = false) => ({
    type: "user", timestamp, message: { content: [{ type: "tool_result", tool_use_id: toolUseId, content, is_error: isError }] },
  });
  const timedCommands = [
    bashTurn("lone-suite", "2026-12-01T10:00:00.000Z", [{ id: "slow-suite", command: "npm test" }]),
    bashResult("2026-12-01T10:00:42.000Z", "slow-suite", "ok"),
    bashTurn("lone-background", "2026-12-01T10:01:00.000Z", [{ id: "background-build", command: "npm run build", run_in_background: true }]),
    bashResult("2026-12-01T10:02:00.000Z", "background-build", "started"),
    bashTurn("parallel-pair", "2026-12-01T10:03:00.000Z", [{ id: "slow-sibling", command: "npm run e2e" }, { id: "quick-sibling", command: "git status" }]),
    bashResult("2026-12-01T10:03:50.000Z", "slow-sibling", "ok"),
    bashResult("2026-12-01T10:03:50.100Z", "quick-sibling", "clean"),
    bashTurn("lone-denied", "2026-12-01T10:04:00.000Z", [{ id: "denied-command", command: "rm -rf /home/u/build" }]),
    bashResult("2026-12-01T10:06:00.000Z", "denied-command", "Permission for this command was denied by a built-in Claude Code safety check, not by the user", true),
    bashTurn("lone-failing-suite", "2026-12-01T10:07:00.000Z", [{ id: "failing-suite", command: "npm run test:slow" }]),
    bashResult("2026-12-01T10:07:15.000Z", "failing-suite", "Exit code 1\nnot ok 4", true),
  ];
  writeFileSync(transcriptPath, [{
    type: "assistant", message: { content: toolUses.map((toolUse) => ({ type: "tool_use", ...toolUse })) },
  }, ...gateRunsAroundALanding, ...setupWorkingResults, ...timedCommands].map((entry) => JSON.stringify(entry)).join("\n"));
  const digestProcess = spawnSync(process.execPath, [scriptPath, transcriptPath, "--no-git"], {
    encoding: "utf8", timeout: 5000,
  });
  equal(digestProcess.status, 0, digestProcess.stderr);
  const digest = JSON.parse(digestProcess.stdout) as SessionDigest;
  deepEqual(digest.specPaths, [livePath.replace("session-spec", "written-spec"), archivePath, livePath]);
  deepEqual(digest.incidents.map((incident) => [incident.kind, incident.toolName]), [
    ["tool-error", "Bash"], ["tool-error", "Bash"], ["hook-denial", "PreToolUse:Agent"],
    ["permission-denial", "Bash"], ["tool-error", "Bash"],
  ]);
  deepEqual(digest.editedFiles, ["/repo/row.css"]);
  deepEqual(digest.slowCommands.map(({ command, durationMs }) => [command, durationMs]), [["npm test", 42000], ["npm run test:slow", 15000]]);
});

test("CLI reduces a synthetic session to ordered incidents without counting metadata as prompts", (context) => {
  const projectsDir = mkdtempSync(join(tmpdir(), "retro-digest-"));
  context.after(() => rmSync(projectsDir, { recursive: true, force: true }));
  const projectDir = join(projectsDir, "synthetic-project");
  mkdirSync(projectDir);
  const transcript = readFileSync(fixturePath, "utf8")
    .replace('"OVERSIZED_TOOL_RESULT"', JSON.stringify("x".repeat(60000)));
  writeFileSync(join(projectDir, "synthetic-session.jsonl"), transcript);
  const digestProcess = spawnSync(process.execPath, [
    scriptPath, "synthetic-session", "--no-git", "--projects-dir", projectsDir,
  ], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 0, digestProcess.stderr);
  const digest = JSON.parse(digestProcess.stdout) as SessionDigest;
  deepEqual(digest.counts, {
    correction: 4, interrupt: 1, "permission-denial": 1, "hook-denial": 1,
    "tool-error": 4, "repeated-failure": 1, "review-rework": 1, compaction: 1,
    "costly-subagent": 1, "oversized-result": 2, revert: 0,
  });
  deepEqual(digest.incidents.filter((incident) => incident.kind === "correction")
    .map((incident) => ({ line: incident.line, explicit: incident.explicit })), [
    { line: 4, explicit: true }, { line: 6, explicit: true }, { line: 29, explicit: true }, { line: 30, explicit: true },
  ]);
  equal(digest.malformedLineCount, 1);
  equal(digest.promptCount, 7);
  equal(digest.lineCount, 30);
  deepEqual(digest.prompts, [
    { line: 4, excerpt: "Actually, keep it deterministic" }, { line: 6, excerpt: "Continue with streaming" },
    { line: 26, excerpt: "Finish the digest" }, { line: 27, excerpt: "I see the diagram tho" },
    { line: 29, excerpt: "look upstream, this used to work until recently" },
    { line: 30, excerpt: "no, look upstream instead" },
  ]);
  equal(digest.sessionId, "synthetic-session");
  equal(digest.startedAt, "2026-10-01T10:00:00Z");
  equal(digest.endedAt, "2026-10-01T10:05:00Z");
  const repeatedFailure = digest.incidents.find((incident) => incident.kind === "repeated-failure");
  equal(repeatedFailure?.line, 10);
  equal(repeatedFailure?.count, 3);
  equal(digest.incidents.find((incident) => incident.kind === "hook-denial")?.toolName, "PreToolUse:Bash");
  ok(digest.incidents.every((incident) => incident.excerpt.length <= 160 && !/[\r\n]/.test(incident.excerpt)));
  deepEqual(digest.incidents.map((incident) => incident.line), digest.incidents.map((incident) => incident.line).sort((first, second) => first - second));
});

test("CLI since selection uses file mtime, excludes subagents, and sorts sessions oldest first", () => {
  const projectsDir = mkdtempSync(join(tmpdir(), "retro-digest-"));
  try {
    const projectDir = join(projectsDir, "project");
    const subagentsDir = join(projectDir, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    for (const [relativePath, modifiedAt] of [
      ["project/old.jsonl", "2026-09-01"],
      ["project/later.jsonl", "2026-10-03"],
      ["project/earlier.jsonl", "2026-10-02"],
      ["project/subagents/child.jsonl", "2026-10-04"],
    ]) {
      if (!relativePath || !modifiedAt) throw new Error("Missing fixture path or date");
      const transcriptPath = join(projectsDir, relativePath);
      copyFileSync(fixturePath, transcriptPath);
      utimesSync(transcriptPath, new Date(modifiedAt), new Date(modifiedAt));
    }
    const digestProcess = spawnSync(process.execPath, [
      scriptPath, "--since", "2026-10-01", "--no-git", "--projects-dir", projectsDir,
    ], { encoding: "utf8", timeout: 5000 });
    equal(digestProcess.status, 0, digestProcess.stderr);
    const digests = JSON.parse(digestProcess.stdout) as SessionDigest[];
    deepEqual(digests.map((digest) => digest.transcriptPath), [
      join(projectDir, "earlier.jsonl"), join(projectDir, "later.jsonl"),
    ]);
    ok(digests.every((digest) => digest.promptCount === 7));
  } finally {
    rmSync(projectsDir, { recursive: true, force: true });
  }
});

test("CLI digests a Codex rollout: prompts, failed commands, a hook block, and a compaction, at their own lines", (context) => {
  const transcriptDirectory = mkdtempSync(join(tmpdir(), "retro-digest-"));
  context.after(() => rmSync(transcriptDirectory, { recursive: true, force: true }));
  const transcriptPath = join(transcriptDirectory, "rollout-codex.jsonl");
  const commandCall = (callId: string, command: string) => ({
    type: "response_item", payload: { type: "function_call", name: "exec_command", call_id: callId, arguments: JSON.stringify({ cmd: command }) },
  });
  const commandOutput = (callId: string, output: unknown) => ({
    type: "response_item", payload: { type: "custom_tool_call_output", call_id: callId, output },
  });
  const lines = [
    ...codexRolloutLines("codex_cli_rs", "Build the export"),
    commandCall("call-1", "npm test"),
    commandOutput("call-1", [{ text: "Script completed\nWall time 0.1 seconds\nOutput:\n" }, { text: JSON.stringify({ chunk_id: "a", exit_code: 1, output: "not ok 1" }) }]),
    commandCall("call-2", "touch src/a.ts"),
    commandOutput("call-2", "Script failed\nOutput:\nScript error:\nCommand blocked by PreToolUse hook: [spec-gate] run /specifying first"),
    { type: "compacted", payload: { message: "summary" } },
    ...codexRolloutLines("codex_cli_rs", "no, that is wrong").slice(1),
    commandCall("call-3", "npm run build"),
    commandOutput("call-3", [{ text: "Script completed\nOutput:\n" }, { text: JSON.stringify({ chunk_id: "b", exit_code: 0, output: "ok" }) }]),
  ];
  writeFileSync(transcriptPath, `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`);
  const digestProcess = spawnSync(process.execPath, [scriptPath, transcriptPath, "--no-git"], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 0, digestProcess.stderr);
  const digest = JSON.parse(digestProcess.stdout) as SessionDigest;
  equal(digest.promptCount, 2);
  equal(digest.lineCount, 10);
  deepEqual(digest.incidents.map((incident) => [incident.kind, incident.line]), [
    ["tool-error", 4], ["hook-denial", 6], ["compaction", 7], ["correction", 8],
  ]);
  equal(digest.incidents.find((incident) => incident.kind === "hook-denial")?.toolName, "PreToolUse");
});

test("CLI refuses a transcript in no format it reads", (context) => {
  const transcriptDirectory = mkdtempSync(join(tmpdir(), "retro-digest-"));
  context.after(() => rmSync(transcriptDirectory, { recursive: true, force: true }));
  const transcriptPath = join(transcriptDirectory, "unknown.jsonl");
  writeFileSync(transcriptPath, `${JSON.stringify({ kind: "note", text: "hello" })}\n`);
  const digestProcess = spawnSync(process.execPath, [scriptPath, transcriptPath, "--no-git"], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 2);
  ok(digestProcess.stderr.includes("no line is a Claude Code or Codex entry"));
});
