import { deepEqual, equal, ok } from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { agyStep, codexRolloutLines } from "../../../hooks/test/harness.mjs";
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

test("CLI digests an agy transcript by conversation id: skips SYSTEM_SDK injections, resolves cwd, drops recovered denials and lookup misses, and tracks MultiEdit, specPaths, compaction, rework, and oversized output", (context) => {
  const rootDirectory = mkdtempSync(join(tmpdir(), "retro-agy-"));
  context.after(() => rmSync(rootDirectory, { recursive: true, force: true }));
  const brainDir = join(rootDirectory, "brain");
  const sessionId = "11111111-2222-3333-4444-555555555555";
  const logsDir = join(brainDir, sessionId, ".system_generated", "logs");
  mkdirSync(logsDir, { recursive: true });
  const workspaceDir = join(rootDirectory, "workspace");
  mkdirSync(workspaceDir);
  const database = new DatabaseSync(join(rootDirectory, "conversation_summaries.db"));
  database.exec("CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, workspace_uris TEXT NOT NULL, non_top_level NUMERIC NOT NULL DEFAULT 0)");
  database.prepare("INSERT INTO conversation_summaries (conversation_id, workspace_uris, non_top_level) VALUES (?, ?, ?)").run(
    sessionId,
    JSON.stringify([`file://${workspaceDir}`]),
    0,
  );
  database.close();
  const specPath = join(homedir(), ".agents/specs/dotfiles/agy-retro-spec.json");
  const gateSkillPath = join(homedir(), ".gemini/config/skills/gating-reviews/SKILL.md");
  const timed = (body: string) => `Created At: 2026-12-27T07:00:00-07:00\nCompleted At: 2026-12-27T07:00:01-07:00\n${body}`;
  const withTime = (step: Record<string, unknown>, createdAt: string, extra: Record<string, unknown> = {}) => ({ ...step, created_at: createdAt, ...extra });
  const steps = [
    withTime(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nFix the agy digest\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>"), "2026-12-27T14:00:00Z"),
    withTime({ step_index: 1, source: "SYSTEM_SDK", type: "USER_INPUT", status: "DONE", content: "<USER_REQUEST>\nShow or explain at a glance in the Display pane; chat gets one line.\n</USER_REQUEST>" }, "2026-12-27T14:00:01Z"),
    withTime(agyStep(2, "PLANNER_RESPONSE", "", [
      { name: "edit_file", args: { Path: JSON.stringify("/repo/a.ts"), Target: JSON.stringify("old"), Replacement: JSON.stringify("new") } },
      { name: "write_file", args: { Path: JSON.stringify(specPath), Content: "\"{\"status\":\"sliced\"", Overwrite: "true" } },
      { name: "run_command", args: { CommandLine: JSON.stringify("which nonexistent-bin"), WaitMsBeforeAsync: "5000" } },
      { name: "run_command", args: { CommandLine: JSON.stringify("npm test"), WaitMsBeforeAsync: "5000" } },
      { name: "run_command", args: { CommandLine: JSON.stringify("echo log"), WaitMsBeforeAsync: "5000" } },
    ]), "2026-12-27T14:00:02Z"),
    withTime(agyStep(3, "GENERIC", timed("Encountered error in step execution: tool call denied by pre-tool hook: ERROR: function-limits refused"), [], "ERROR"), "2026-12-27T14:00:03Z", { error: "tool call denied by pre-tool hook: ERROR: function-limits refused" }),
    withTime(agyStep(4, "GENERIC", timed("Created file."), [], "DONE"), "2026-12-27T14:00:04Z"),
    withTime(agyStep(5, "GENERIC", timed("Command exited with code 1."), [], "DONE"), "2026-12-27T14:00:05Z", { exit_code: 1 }),
    withTime(agyStep(6, "GENERIC", timed("Command exited with code 1.\nnot ok 1"), [], "DONE"), "2026-12-27T14:00:06Z", { exit_code: 1 }),
    withTime(agyStep(7, "GENERIC", timed("tool call denied by pre-tool hook: printed from log"), [], "DONE"), "2026-12-27T14:00:06Z"),
    withTime(agyStep(8, "PLANNER_RESPONSE", "", [
      { name: "edit_file", args: { Path: "/repo/a.ts", Target: "old", Replacement: "smaller" } },
      { name: "run_command", args: { CommandLine: "npm test", WaitMsBeforeAsync: 5000 } },
      { name: "read_file", args: { Path: JSON.stringify(gateSkillPath) } },
      { name: "read_file", args: { Path: JSON.stringify(gateSkillPath) } },
      { name: "run_command", args: { CommandLine: "cat big.log", WaitMsBeforeAsync: 5000 } },
      { name: "edit_file", args: { Path: "/repo/b.ts", Target: "x", Replacement: "y" } },
    ]), "2026-12-27T14:00:07Z"),
    withTime(agyStep(9, "GENERIC", timed("Applied 1 edit"), [], "DONE"), "2026-12-27T14:00:08Z"),
    withTime(agyStep(10, "GENERIC", timed("Command exited with code 1.\nnot ok 2"), [], "DONE"), "2026-12-27T14:00:09Z", { exit_code: 1 }),
    withTime(agyStep(11, "GENERIC", timed("skill text"), [], "DONE"), "2026-12-27T14:00:10Z"),
    withTime(agyStep(12, "GENERIC", timed("skill text"), [], "DONE"), "2026-12-27T14:00:11Z"),
    withTime(agyStep(13, "GENERIC", timed("x".repeat(60000)), [], "DONE"), "2026-12-27T14:00:12Z"),
    withTime(agyStep(14, "GENERIC", timed("Encountered error in step execution: tool call denied by pre-tool hook: [spec-gate] run /specifying"), [], "ERROR"), "2026-12-27T14:00:13Z", { error: "tool call denied by pre-tool hook: [spec-gate] run /specifying" }),
    withTime({ step_index: 15, source: "SYSTEM", type: "CHECKPOINT", status: "DONE", content: "# Resuming from a compaction\nSummary" }, "2026-12-27T14:00:14Z"),
    withTime(agyStep(16, "USER_INPUT", "<USER_REQUEST>\nno, fix the parser instead\n</USER_REQUEST>"), "2026-12-27T14:00:15Z"),
  ];
  writeFileSync(join(logsDir, "transcript.jsonl"), `${steps.map((step) => JSON.stringify(step)).join("\n")}\n`);
  const digestProcess = spawnSync(process.execPath, [scriptPath, sessionId, "--no-git", "--agy-dir", brainDir], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 0, digestProcess.stderr);
  const digest = JSON.parse(digestProcess.stdout) as SessionDigest;
  equal(digest.sessionId, sessionId);
  equal(digest.cwd, workspaceDir);
  equal(digest.startedAt, "2026-12-27T14:00:00Z");
  equal(digest.endedAt, "2026-12-27T14:00:15Z");
  equal(digest.promptCount, 2);
  deepEqual(digest.prompts, [{ line: 17, excerpt: "no, fix the parser instead" }]);
  deepEqual(digest.editedFiles, [specPath, "/repo/a.ts"]);
  deepEqual(digest.specPaths, [specPath]);
  deepEqual(digest.incidents.map((incident) => [incident.kind, incident.line, incident.toolName ?? null]), [
    ["tool-error", 7, "Bash"],
    ["review-rework", 9, null],
    ["tool-error", 11, "Bash"],
    ["repeated-failure", 11, "Bash"],
    ["oversized-result", 14, "Bash"],
    ["hook-denial", 15, "PreToolUse:MultiEdit"],
    ["compaction", 16, null],
    ["correction", 17, null],
  ]);
  equal(digest.incidents.some((incident) => incident.excerpt.includes("Created At:")), false);
});

test("CLI since selection discovers top-level agy transcripts, excludes non_top_level subagents, and isolates --agy-dir from Claude projects", (context) => {
  const rootDirectory = mkdtempSync(join(tmpdir(), "retro-agy-since-"));
  context.after(() => rmSync(rootDirectory, { recursive: true, force: true }));
  const brainDir = join(rootDirectory, "brain");
  const database = new DatabaseSync(join(rootDirectory, "conversation_summaries.db"));
  database.exec("CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, workspace_uris TEXT NOT NULL, non_top_level NUMERIC NOT NULL DEFAULT 0)");
  const insert = database.prepare("INSERT INTO conversation_summaries (conversation_id, workspace_uris, non_top_level) VALUES (?, ?, ?)");
  const writeAgySession = (id: string, modifiedAt: string, nonTopLevel: number) => {
    const logsDir = join(brainDir, id, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    const transcriptPath = join(logsDir, "transcript.jsonl");
    writeFileSync(transcriptPath, `${JSON.stringify(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nhello\n</USER_REQUEST>"))}\n`);
    utimesSync(transcriptPath, new Date(modifiedAt), new Date(modifiedAt));
    insert.run(id, "[]", nonTopLevel);
    return transcriptPath;
  };
  writeAgySession("old-top", "2026-09-01", 0);
  const laterPath = writeAgySession("later-top", "2026-10-03", 0);
  const earlierPath = writeAgySession("earlier-top", "2026-10-02", 0);
  writeAgySession("child-subagent", "2026-10-04", 1);
  database.close();
  const digestProcess = spawnSync(process.execPath, [scriptPath, "--since", "2026-10-01", "--no-git", "--agy-dir", brainDir], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 0, digestProcess.stderr);
  const digests = JSON.parse(digestProcess.stdout) as SessionDigest[];
  deepEqual(digests.map((digest) => [digest.sessionId, digest.transcriptPath]), [
    ["earlier-top", earlierPath],
    ["later-top", laterPath],
  ]);
});

test("CLI refuses a transcript in no format it reads", (context) => {
  const transcriptDirectory = mkdtempSync(join(tmpdir(), "retro-digest-"));
  context.after(() => rmSync(transcriptDirectory, { recursive: true, force: true }));
  const transcriptPath = join(transcriptDirectory, "unknown.jsonl");
  writeFileSync(transcriptPath, `${JSON.stringify({ kind: "note", text: "hello" })}\n`);
  const digestProcess = spawnSync(process.execPath, [scriptPath, transcriptPath, "--no-git"], { encoding: "utf8", timeout: 5000 });
  equal(digestProcess.status, 2);
  ok(digestProcess.stderr.includes("no line is a Claude Code, Codex, Antigravity, or pi entry"));
});

test("CLI agy edge cases: step_index correlation across missing steps and ERROR_MESSAGE/EPHEMERAL_MESSAGE, CANCELED tool steps, background task completions, persisted-output marker, non-hook ERROR, truncated CRLF CommandLine, transcript_full.jsonl preference, relative --agy-dir, empty agy files, and locked Codex format", (context) => {
  const rootDirectory = mkdtempSync(join(tmpdir(), "retro-agy-edges-"));
  context.after(() => rmSync(rootDirectory, { recursive: true, force: true }));
  const brainDir = join(rootDirectory, "brain");
  const workspaceDir = join(rootDirectory, "workspace");
  mkdirSync(workspaceDir);
  const database = new DatabaseSync(join(rootDirectory, "conversation_summaries.db"));
  database.exec("CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, workspace_uris TEXT NOT NULL, non_top_level NUMERIC NOT NULL DEFAULT 0)");
  const insert = database.prepare("INSERT INTO conversation_summaries (conversation_id, workspace_uris, non_top_level) VALUES (?, ?, ?)");
  const gateSkillPath = join(homedir(), ".gemini/config/skills/gating-reviews/SKILL.md");
  const specPath = join(homedir(), ".agents/specs/dotfiles/agy-edge-spec.json");
  const doubleTimed = (body: string) => `Created At: 2026-12-27T07:00:00-07:00\nCompleted At: 2026-12-27T07:00:01-07:00\nCreated At: 2026-12-27T07:00:00-07:00\nCompleted At: 2026-12-27T07:00:01-07:00\n${body}`;

  const topId = "22222222-3333-4444-5555-666666666666";
  const topLogs = join(brainDir, topId, ".system_generated", "logs");
  mkdirSync(topLogs, { recursive: true });
  writeFileSync(join(topLogs, "transcript.jsonl"), `${JSON.stringify(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nstale compact\n</USER_REQUEST>"))}\n`);
  const edgeSteps = [
    agyStep(0, "USER_INPUT", "<USER_REQUEST>\nFix edge cases\n</USER_REQUEST>"),
    agyStep(1, "PLANNER_RESPONSE", "", [{ name: "run_command", args: { CommandLine: "interrupted-cmd" } }]),
    agyStep(3, "PLANNER_RESPONSE", "", [
      { name: "read_file", args: { Path: gateSkillPath } },
      { name: "edit_file", args: { Path: "/repo/cancel.ts", Target: "a", Replacement: "b" } },
      { name: "run_command", args: { CommandLine: "node ~/.claude/skills/landing/land.ts", WaitMsBeforeAsync: 500 } },
      { name: "run_command", args: { CommandLine: "npm test", WaitMsBeforeAsync: 500 } },
      { name: "run_command", args: { CommandLine: "cat huge.log", WaitMsBeforeAsync: 5000 } },
      { name: "run_command", args: { CommandLine: "npm run slow", WaitMsBeforeAsync: 5000 } },
      { name: "run_command", args: { CommandLine: `"node ~/.claude/skills/specifying/validate.ts ${specPath}\\r\\ngrep -q missing foo`, WaitMsBeforeAsync: "5000" } },
    ]),
    agyStep(4, "GENERIC", "skill body", [], "DONE"),
    { step_index: 99, source: "SYSTEM", type: "ERROR_MESSAGE", status: "DONE", content: "transient notice" },
    { step_index: 100, source: "SYSTEM", type: "EPHEMERAL_MESSAGE", status: "DONE", content: "ephemeral" },
    agyStep(5, "GENERIC", "Step was canceled", [], "CANCELED"),
    agyStep(6, "GENERIC", "Tool is running as a background task with task id: conv/task-land", [], "RUNNING"),
    agyStep(7, "GENERIC", "Tool is running as a background task with task id: conv/task-test", [], "RUNNING"),
    agyStep(8, "GENERIC", "The tool's output was truncated due to being too long. You can find the full output in a file at file:///tmp/out.txt", [], "DONE"),
    { ...agyStep(9, "GENERIC", doubleTimed("tool call denied by pre-tool hook: quoted in stdout"), [], "ERROR"), error: "command timed out after 30s" },
    { ...agyStep(10, "GENERIC", "Command exited with code 1.", [], "DONE"), exit_code: 1 },
    agyStep(11, "SYSTEM_MESSAGE", '<SYSTEM_MESSAGE>\n[Message] content=Task id "conv/task-land" finished with result:\nCommand exited with code 0.\n{"outcome":"COMMITTED","commit":"abc1234"}\n</SYSTEM_MESSAGE>'),
    agyStep(12, "SYSTEM_MESSAGE", '<SYSTEM_MESSAGE>\n[Message] content=Task id "conv/task-test" finished with result:\nCommand exited with code 1.\nnot ok 1\n</SYSTEM_MESSAGE>'),
    agyStep(13, "PLANNER_RESPONSE", "", [
      { name: "read_file", args: { Path: gateSkillPath } },
      { name: "run_command", args: { CommandLine: "npm run slow", WaitMsBeforeAsync: 5000 } },
    ]),
    agyStep(14, "GENERIC", "skill body", [], "DONE"),
    agyStep(15, "GENERIC", "passed", [], "DONE"),
  ];
  writeFileSync(join(topLogs, "transcript_full.jsonl"), `${edgeSteps.map((step) => JSON.stringify(step)).join("\n")}\n`);
  insert.run(topId, JSON.stringify([`file://${workspaceDir}`]), 0);

  const emptyId = "33333333-4444-5555-6666-777777777777";
  const emptyLogs = join(brainDir, emptyId, ".system_generated", "logs");
  mkdirSync(emptyLogs, { recursive: true });
  writeFileSync(join(emptyLogs, "transcript_full.jsonl"), "");
  insert.run(emptyId, JSON.stringify([`file://${workspaceDir}`]), 0);

  const ephemeralId = "44444444-5555-6666-7777-888888888888";
  const ephemeralLogs = join(brainDir, ephemeralId, ".system_generated", "logs");
  mkdirSync(ephemeralLogs, { recursive: true });
  writeFileSync(join(ephemeralLogs, "transcript_full.jsonl"), `${JSON.stringify({ step_index: 0, source: "SYSTEM", type: "EPHEMERAL_MESSAGE", status: "DONE", content: "hi" })}\n`);
  insert.run(ephemeralId, JSON.stringify([`file://${workspaceDir}`]), 0);

  const subId = "55555555-6666-7777-8888-999999999999";
  const subLogs = join(brainDir, subId, ".system_generated", "logs");
  mkdirSync(subLogs, { recursive: true });
  writeFileSync(join(subLogs, "transcript_full.jsonl"), `${JSON.stringify(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nsub\n</USER_REQUEST>"))}\n`);
  insert.run(subId, JSON.stringify([`file://${workspaceDir}`]), 1);
  database.close();

  const relSince = spawnSync(process.execPath, [scriptPath, "--since", "2020-01-01", "--no-git", "--agy-dir", "."], { cwd: brainDir, encoding: "utf8", timeout: 5000 });
  equal(relSince.status, 0, relSince.stderr);
  const sinceDigests = JSON.parse(relSince.stdout) as SessionDigest[];
  deepEqual(sinceDigests.map((digest) => digest.sessionId).sort(), [topId, emptyId, ephemeralId].sort());
  const topDigest = sinceDigests.find((digest) => digest.sessionId === topId);
  ok(topDigest);
  ok(topDigest.transcriptPath.endsWith("transcript_full.jsonl"));
  deepEqual(topDigest.editedFiles, []);
  deepEqual(topDigest.specPaths, [specPath]);
  deepEqual(topDigest.incidents.map((incident) => [incident.kind, incident.line, incident.toolName ?? null]), [
    ["tool-error", 7, "MultiEdit"],
    ["oversized-result", 10, "Bash"],
    ["tool-error", 11, "Bash"],
    ["tool-error", 14, "Bash"],
  ]);
  equal(topDigest.incidents.some((incident) => incident.excerpt.includes("Created At:")), false);

  const codexPath = join(rootDirectory, "codex-with-checkpoint.jsonl");
  const codexLines = [
    ...codexRolloutLines("codex_cli_rs", "Check format lock"),
    { type: "response_item", payload: { type: "function_call", name: "exec_command", call_id: "c1", arguments: JSON.stringify({ cmd: "npm test" }) } },
    { type: "response_item", payload: { type: "custom_tool_call_output", call_id: "c1", output: "Process exited with code 1\nfail" } },
    { type: "CHECKPOINT", step_index: 4, content: "checkpoint" },
  ];
  writeFileSync(codexPath, `${codexLines.map((line) => JSON.stringify(line)).join("\n")}\n`);
  const codexProcess = spawnSync(process.execPath, [scriptPath, codexPath, "--no-git"], { encoding: "utf8", timeout: 5000 });
  equal(codexProcess.status, 0, codexProcess.stderr);
  const codexDigest = JSON.parse(codexProcess.stdout) as SessionDigest;
  equal(codexDigest.promptCount, 1);
  deepEqual(codexDigest.incidents.map((incident) => [incident.kind, incident.line]), [["tool-error", 4]]);
});

test("CLI discovers Codex rollouts by session id and --since, extracts gitBranch and slowCommands, excludes subagent rollouts, and isolates --codex-dir", (context) => {
  const codexDir = mkdtempSync(join(tmpdir(), "retro-codex-dir-"));
  context.after(() => rmSync(codexDir, { recursive: true, force: true }));
  const dayDir = join(codexDir, "2026", "12", "27");
  mkdirSync(dayDir, { recursive: true });
  const writeRollout = (filename: string, lines: object[], modifiedAt: string) => {
    const filePath = join(dayDir, filename);
    writeFileSync(filePath, `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`);
    utimesSync(filePath, new Date(modifiedAt), new Date(modifiedAt));
    return filePath;
  };
  const topCliId = "01a2ba1f-4740-7ae1-ab25-7af5e048819a";
  const topCliPath = writeRollout(`rollout-2026-12-27T17-49-01-${topCliId}.jsonl`, [
    {
      timestamp: "2026-12-27T17:49:01.000Z",
      type: "session_meta",
      payload: { id: topCliId, cwd: "/repo/work", source: "cli", git: { branch: "feat/codex-retro" } },
    },
    { timestamp: "2026-12-27T17:49:02.000Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Run the suite" }] } },
    { timestamp: "2026-12-27T17:49:05.000Z", type: "response_item", payload: { type: "function_call", name: "exec_command", call_id: "slow-1", arguments: JSON.stringify({ cmd: "npm test" }) } },
    { timestamp: "2026-12-27T17:49:30.000Z", type: "response_item", payload: { type: "function_call_output", call_id: "slow-1", output: "ok" } },
    { timestamp: "2026-12-27T17:49:31.000Z", type: "response_item", payload: { type: "custom_tool_call", name: "exec", call_id: "multi-1", input: 'await tools.exec_command({ cmd: "npm run a" }); await tools.exec_command({ cmd: "npm run b" });' } },
    { timestamp: "2026-12-27T17:50:00.000Z", type: "response_item", payload: { type: "custom_tool_call_output", call_id: "multi-1", output: "ok" } },
  ], "2026-12-27T17:50:00Z");

  const topExecId = "01a2b846-99a6-7501-b7f2-73395256d067";
  const topExecPath = writeRollout(`rollout-2026-12-27T09-12-45-${topExecId}.jsonl`, [
    { timestamp: "2026-12-27T09:12:45.000Z", type: "session_meta", payload: { id: topExecId, cwd: "/repo/work", source: "exec" } },
    { timestamp: "2026-12-27T09:12:46.000Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Headless run" }] } },
  ], "2026-12-27T09:15:00Z");

  writeRollout("rollout-2026-12-27T18-06-45-01a2ba2f-8238-7982-abeb-6dffcf3b1464.jsonl", [
    {
      timestamp: "2026-12-27T18:06:45.000Z",
      type: "session_meta",
      payload: {
        id: "01a2ba2f-8238-7982-abeb-6dffcf3b1464",
        parent_thread_id: topCliId,
        cwd: "/repo/work",
        source: { subagent: { thread_spawn: { parent_thread_id: topCliId, depth: 1 } } },
      },
    },
    { timestamp: "2026-12-27T18:06:46.000Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Subagent task" }] } },
  ], "2026-12-27T18:07:00Z");

  writeRollout("rollout-2026-11-01T10-00-00-01a10000-0000-7000-8000-000000000001.jsonl", [
    { timestamp: "2026-11-01T10:00:00.000Z", type: "session_meta", payload: { id: "01a10000-0000-7000-8000-000000000001", cwd: "/repo/work", source: "cli" } },
  ], "2026-11-01T10:00:00Z");

  const byId = spawnSync(process.execPath, [scriptPath, topCliId, "--no-git", "--codex-dir", codexDir], { encoding: "utf8", timeout: 5000 });
  equal(byId.status, 0, byId.stderr);
  const byIdDigest = JSON.parse(byId.stdout) as SessionDigest;
  equal(byIdDigest.sessionId, topCliId);
  equal(byIdDigest.transcriptPath, topCliPath);
  equal(byIdDigest.gitBranch, "feat/codex-retro");
  deepEqual(byIdDigest.slowCommands, [{ line: 4, command: "npm test", durationMs: 25000 }]);

  const sinceRun = spawnSync(process.execPath, [scriptPath, "--since", "2026-12-01", "--no-git", "--codex-dir", codexDir], { encoding: "utf8", timeout: 5000 });
  equal(sinceRun.status, 0, sinceRun.stderr);
  const sinceDigests = JSON.parse(sinceRun.stdout) as SessionDigest[];
  deepEqual(sinceDigests.map((digest) => [digest.sessionId, digest.transcriptPath]), [
    [topExecId, topExecPath],
    [topCliId, topCliPath],
  ]);
});
