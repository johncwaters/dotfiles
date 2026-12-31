import { deepEqual, equal, match, ok } from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, beforeEach, test } from "node:test";
import { pathToFileURL } from "node:url";
import bridgeHooks from "../../pi/hook-bridge.mjs";
import { defaultPiSessionsDir, findPiTranscript, listPiTranscriptsSince } from "../../skills/running-retros/lib/pi-transcript.mjs";
import { piToolCall } from "../agent-payload.mjs";
import { HOOKS_DIRECTORY, makeRepository, removeAll } from "./harness.mjs";

const homeDirectory = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "pi-bridge-home-")));
process.env.HOME = homeDirectory;
process.env.XDG_STATE_HOME = path.join(homeDirectory, "state");
const repository = fs.realpathSync(makeRepository("one\n", "one\n"));
const sessionFile = path.join(homeDirectory, "2026-12-31_session-1.jsonl");
after(() => {
  fs.rmSync(homeDirectory, { recursive: true, force: true });
  removeAll();
});

function wire(hooks) {
  fs.mkdirSync(path.join(homeDirectory, ".claude"), { recursive: true });
  fs.writeFileSync(path.join(homeDirectory, ".claude", "settings.json"), JSON.stringify({ hooks }));
}

function hookScript(source) {
  const scriptPath = path.join(fs.mkdtempSync(path.join(homeDirectory, "hook-")), "hook.mjs");
  fs.writeFileSync(scriptPath, `import fs from "node:fs";\nconst payload = JSON.parse(fs.readFileSync(0, "utf8"));\n${source}\n`);
  return `node ${scriptPath}`;
}

function sharedHook(scriptName) {
  return `node ${path.join(HOOKS_DIRECTORY, scriptName)}`;
}

function onTool(matcher, command, timeout) {
  return [{ matcher, hooks: [{ type: "command", command, timeout }] }];
}

function writeSession(...messages) {
  const entries = [{ type: "session", version: 3, id: "session-1", cwd: repository }, ...messages.map((message) => ({ type: "message", message }))];
  fs.writeFileSync(sessionFile, `${entries.map((entry) => JSON.stringify(entry)).join("\n")}\n`);
  return messages.map((message) => ({ type: "message", message }));
}

function startPi({ hasUI = true, isConfirmed = false, branch = [], savedSession = sessionFile, tools = [] } = {}) {
  const handlers = new Map();
  const shown = [];
  const session = {
    cwd: repository,
    hasUI,
    sessionManager: { getSessionId: () => "session-1", getSessionFile: () => savedSession, getBranch: () => branch },
    ui: { confirm: async (title, text) => { shown.push(`${title} ${text}`); return isConfirmed; }, notify: (text) => shown.push(text) },
  };
  bridgeHooks({ getAllTools: () => tools, on: (name, handler) => handlers.set(name, handler) });
  return { shown, fire: (name, event = {}) => handlers.get(name)(event, session) };
}

const editCall = { toolName: "edit", toolCallId: "call-1", input: { path: "a.txt", edits: [{ oldText: "one", newText: "two" }] } };

beforeEach(() => writeSession());

test("each pi call reaches the hooks under Claude's tool name and input, and only matching hooks run", async () => {
  const seenPath = path.join(homeDirectory, "seen.jsonl");
  const record = hookScript(`fs.appendFileSync(${JSON.stringify(seenPath)}, JSON.stringify([payload.tool_name, payload.tool_input, process.argv.slice(2)]) + "\\n");`);
  wire({ PreToolUse: [...onTool("Write|Edit|MultiEdit", record), ...onTool("Bash, Read|Grep", record), ...onTool("^mcp__docs__", `${record} --agent=claude`)] });
  const pi = startPi();
  await pi.fire("tool_call", editCall);
  await pi.fire("tool_call", { toolName: "write", toolCallId: "2", input: { path: "~/b.txt", content: "b" } });
  await pi.fire("tool_call", { toolName: "read", toolCallId: "3", input: { path: "/c.txt", limit: 5 } });
  await pi.fire("tool_call", { toolName: "bash", toolCallId: "4", input: { command: "npm ci > /tmp/ci.log 2>&1 & echo $!" } });
  await pi.fire("tool_call", { toolName: "bash", toolCallId: "5", input: { command: "true && npm ci" } });
  await pi.fire("tool_call", { toolName: "mcp__docs__find", toolCallId: "6", input: { query: "x" } });
  await pi.fire("tool_call", { toolName: "codemode", toolCallId: "7", input: {} });
  await pi.fire("tool_call", { toolName: "read", toolCallId: "8", input: { path: pathToFileURL("/c d.txt").href } });
  await pi.fire("tool_call", { toolName: "read", toolCallId: "9", input: { path: "@types/x.d.ts" } });
  await pi.fire("tool_call", { toolName: "grep", toolCallId: "10", input: { pattern: "key", path: "~/.ssh" } });
  await pi.fire("tool_call", { toolName: "bash", toolCallId: "11", input: { command: "npm ci; true & echo $!" } });
  deepEqual(fs.readFileSync(seenPath, "utf8").trim().split("\n").map((line) => JSON.parse(line)), [
    ["MultiEdit", { file_path: path.join(repository, "a.txt"), edits: [{ old_string: "one", new_string: "two" }] }, ["--agent=pi"]],
    ["Write", { file_path: path.join(homeDirectory, "b.txt"), content: "b" }, ["--agent=pi"]],
    ["Read", { file_path: "/c.txt", limit: 5 }, ["--agent=pi"]],
    ["Bash", { command: "npm ci > /tmp/ci.log 2>&1 & echo $!", run_in_background: true }, ["--agent=pi"]],
    ["Bash", { command: "true && npm ci", run_in_background: false }, ["--agent=pi"]],
    ["mcp__docs__find", { query: "x" }, ["--agent=claude"]],
    ["Read", { file_path: "/c d.txt" }, ["--agent=pi"]],
    ["Read", { file_path: path.join(repository, "@types/x.d.ts") }, ["--agent=pi"]],
    ["Grep", { pattern: "key", path: path.join(homeDirectory, ".ssh") }, ["--agent=pi"]],
    ["Bash", { command: "npm ci; true & echo $!", run_in_background: false }, ["--agent=pi"]],
  ]);
});

test("a refusal in any of the three forms blocks the call with its reason", async () => {
  const refusals = [
    `process.stdout.write(JSON.stringify({ hookSpecificOutput: { permissionDecision: "deny", permissionDecisionReason: "not here" } }));`,
    `process.stdout.write(JSON.stringify({ decision: "block", reason: "not here" }));`,
    `process.stderr.write("not here"); process.exitCode = 2;`,
  ];
  for (const refusal of refusals) {
    wire({ PreToolUse: onTool("MultiEdit", hookScript(refusal)) });
    deepEqual(await startPi().fire("tool_call", editCall), { block: true, reason: "PreToolUse:MultiEdit hook error: not here" });
  }
});

test("an ask is put to the carbon unit, and refused when nobody can answer", async () => {
  wire({ PreToolUse: onTool("MultiEdit", hookScript(`process.stdout.write(JSON.stringify({ hookSpecificOutput: { permissionDecision: "ask", permissionDecisionReason: "sure?" } }));`)) });
  const confirming = startPi({ isConfirmed: true });
  equal(await confirming.fire("tool_call", editCall), undefined);
  deepEqual(confirming.shown, ["Allow edit? sure?"]);
  equal((await startPi({ isConfirmed: false }).fire("tool_call", editCall)).block, true);
  equal((await startPi({ hasUI: false, isConfirmed: true }).fire("tool_call", editCall)).block, true);
});

test("a crashing, hanging, garbled, or missing hook, or broken settings, never blocks pi", async () => {
  const brokenHooks = ["setsid sleep 2 & exit 0", hookScript("throw new Error('crash');"), "sleep 30", hookScript(`process.stdout.write("{not json");`), "/nowhere/hook"];
  for (const command of brokenHooks) {
    wire({ PreToolUse: onTool("MultiEdit", command, 0.5) });
    equal(await startPi().fire("tool_call", editCall), undefined, command);
  }
  fs.writeFileSync(path.join(homeDirectory, ".claude", "settings.json"), "{");
  const pi = startPi();
  equal(await pi.fire("tool_call", editCall), undefined);
  match(pi.shown[0], /hooks did not run for PreToolUse/);
  fs.rmSync(path.join(homeDirectory, ".claude", "settings.json"));
  equal(await startPi().fire("tool_call", editCall), undefined);
});

test("session start notes reach the first turn once, and again after a compaction", async () => {
  wire({ SessionStart: [{ hooks: [{ type: "command", command: hookScript("process.stdout.write(`started by ${payload.source}`);") }] }] });
  const pi = startPi();
  await pi.fire("session_start", { reason: "startup" });
  deepEqual(await pi.fire("before_agent_start"), { message: { customType: "dotfiles-session-start", content: "started by startup", display: false } });
  equal(await pi.fire("before_agent_start"), undefined);
  await pi.fire("session_compact");
  equal((await pi.fire("before_agent_start")).message.content, "started by compact");
  await pi.fire("session_compact");
  const midRunResult = { toolName: "read", toolCallId: "1", input: { path: "a.txt" }, content: [], isError: false };
  equal(await pi.fire("tool_result", { ...midRunResult, parentToolCallId: "0" }), undefined);
  deepEqual(await pi.fire("tool_result", midRunResult), { content: [{ type: "text", text: "started by compact" }] });
  equal(await pi.fire("before_agent_start"), undefined);
  await pi.fire("session_start", { reason: "reload" });
  equal(await pi.fire("before_agent_start"), undefined);
});

test("a handler pi cannot run is skipped while the guard beside it still refuses", async () => {
  const [guard] = onTool("MultiEdit", hookScript(`process.stderr.write("not here"); process.exitCode = 2;`));
  wire({ PreToolUse: [{ matcher: "MultiEdit", hooks: [{ type: "http", url: "http://127.0.0.1:1/x" }, ...guard.hooks] }] });
  equal((await startPi().fire("tool_call", editCall)).block, true);
});

test("a raw commit is refused without a saved session, and allowed after a typed landing skill", async () => {
  wire({ PreToolUse: onTool("Bash", sharedHook("guard-workflow.mjs")) });
  const commitCall = { toolName: "bash", toolCallId: "1", input: { command: "git commit -m x" } };
  equal((await startPi({ savedSession: null, hasUI: false }).fire("tool_call", commitCall)).block, true);
  writeSession({ role: "user", content: [{ type: "text", text: '<skill name="landing" location="/s/landing/SKILL.md">\nsteps\n</skill>\n\ncommit locally' }] });
  equal(await startPi().fire("tool_call", commitCall), undefined);
});

test("hooks written as inline shell or with an argument list run as written", async () => {
  const guardPath = hookScript(`process.stderr.write("not here"); process.exitCode = 2;`).slice("node ".length);
  for (const handler of [{ command: "node", args: [guardPath] }, { command: `echo '{"decision":"block","reason":"not here"}'` }, { command: `echo '{"decision":"block","reason":"not here"}'; sleep 20 &` }]) {
    wire({ PreToolUse: [{ matcher: "MultiEdit", hooks: [{ type: "command", timeout: 10, ...handler }] }] });
    deepEqual(await startPi().fire("tool_call", editCall), { block: true, reason: "PreToolUse:MultiEdit hook error: not here" }, handler.command);
  }
});

test("only a command whose every long part is redirected and detached counts as background", () => {
  const isBackground = (command) => piToolCall("bash", { command }, repository).tool_input.run_in_background;
  const detached = ["npm ci > /tmp/x.log 2>&1 & echo $! > /tmp/x.pid", "(npm ci; npm test) > /tmp/x.log 2>&1 & echo $!", "nohup npm ci &> /tmp/x.log &\necho \"pid: $!\"", "cd web && npm ci > /tmp/x.log 2>&1 &", "bash -c 'npm ci; npm test' > /tmp/x.log 2>&1 & disown"];
  const foreground = ["npm ci", "npm ci & echo $!", "npm ci # &", "npm ci && true > /tmp/x.log 2>&1 &", "echo go && npm ci; make > /tmp/x.log 2>&1 &", "echo y | npm ci", "npm ci; true > /tmp/x.log 2>&1 &", "echo $(npm ci) &", "echo \"$(npm ci)\"", "npm ci > /tmp/x.log 2>&1"];
  deepEqual(detached.filter((command) => !isBackground(command)), []);
  deepEqual(foreground.filter(isBackground), []);
});

test("a tool named after an object's own machinery is passed through, never thrown on", () => {
  for (const toolName of ["__proto__", "hasOwnProperty"]) equal(piToolCall(toolName, {}, repository).tool_name, toolName);
});

test("a pi release that changes a tool's arguments is named at session start", async () => {
  const builtin = (name, ...argumentNames) => ({ name, sourceInfo: { source: "builtin" }, parameters: { properties: Object.fromEntries(argumentNames.map((argumentName) => [argumentName, {}])) } });
  const pi = startPi({ tools: [builtin("read", "path"), builtin("edit", "path", "oldText")] });
  await pi.fire("session_start", { reason: "startup" });
  match(pi.shown[0], /arguments changed: edit$/);
});

test("findings on a script's own calls leave its data alone and join the script's result", async () => {
  wire({ PostToolUse: onTool("Read", hookScript(`process.stdout.write(JSON.stringify({ hookSpecificOutput: { additionalContext: "x".repeat(20000) } }));`)) });
  const pi = startPi();
  const nestedRead = { toolName: "read", toolCallId: "1/1", parentToolCallId: "1", input: { path: "a.txt" }, content: [], isError: false };
  equal(await pi.fire("tool_result", nestedRead), undefined);
  const [added] = (await pi.fire("tool_result", { toolName: "codemode", toolCallId: "1", input: {}, content: [], isError: false })).content;
  match(added.text, /^x{10000}\n\[cut at 10000 characters; full text in /);
});

test("findings after an edit join its result, and a failed call reports none", async () => {
  wire({ PostToolUse: onTool("MultiEdit", hookScript(`process.stdout.write(JSON.stringify({ hookSpecificOutput: { additionalContext: "lint finding" } }));`)) });
  const pi = startPi();
  const content = [{ type: "text", text: "edited" }];
  deepEqual(await pi.fire("tool_result", { ...editCall, content, isError: false }), { content: [...content, { type: "text", text: "lint finding" }] });
  equal(await pi.fire("tool_result", { ...editCall, content, isError: true }), undefined);
});

test("reading a nested file brings the AGENTS.md files pi did not load, once", async () => {
  fs.mkdirSync(path.join(repository, "nested"), { recursive: true });
  fs.writeFileSync(path.join(repository, "AGENTS.md"), "root rule\n");
  fs.writeFileSync(path.join(repository, "nested", "AGENTS.md"), "nested rule\n");
  fs.writeFileSync(path.join(repository, "nested", "code.txt"), "code\n");
  wire({ PostToolUse: onTool("Read", sharedHook("load-agents-md.mjs")) });
  const pi = startPi();
  const readResult = { toolName: "read", toolCallId: "1", input: { path: "nested/code.txt" }, content: [], isError: false };
  const [added] = (await pi.fire("tool_result", readResult)).content;
  match(added.text, /pi did not load[\s\S]*nested rule/);
  ok(!added.text.includes("root rule"));
  equal(await pi.fire("tool_result", readResult), undefined);
});

test("the shared guards judge a pi session: a foreground install is refused and a detached one runs", async () => {
  wire({ PreToolUse: onTool("Bash", sharedHook("guard-workflow.mjs")) });
  const pi = startPi();
  match((await pi.fire("tool_call", { toolName: "bash", toolCallId: "1", input: { command: "npm install" } })).reason, /in pi `<command>/);
  equal(await pi.fire("tool_call", { toolName: "bash", toolCallId: "2", input: { command: "npm install > /tmp/i.log 2>&1 & echo $!" } }), undefined);
});

test("an attended turn that leaves its edits uncommitted is sent back once, an unattended or aborted one never", async () => {
  fs.writeFileSync(path.join(repository, "a.txt"), "two\n");
  const branch = writeSession(
    { role: "user", content: [{ type: "text", text: "change a.txt" }] },
    { role: "assistant", content: [{ type: "toolCall", id: "call-1", name: "edit", arguments: editCall.input }] },
    { role: "toolResult", toolCallId: "call-1", toolName: "edit", content: [{ type: "text", text: "edited" }], isError: false },
    { role: "assistant", content: [{ type: "text", text: "Done." }] },
  );
  wire({ Stop: [{ hooks: [{ type: "command", command: sharedHook("block-unfinished-stop.mjs") }] }] });
  const settled = { outcome: "completed", entries: [] };
  const pi = startPi({ branch });
  equal(await pi.fire("agent_before_settle", { ...settled, outcome: "aborted" }), undefined);
  const sentBack = await pi.fire("agent_before_settle", settled);
  equal(sentBack.continue, true);
  match(sentBack.entries[0].content, /^Stop hook feedback:\n[\s\S]*uncommitted edits[\s\S]*a\.txt/);
  equal(await pi.fire("agent_before_settle", settled), undefined);
  equal(await startPi({ branch, hasUI: false }).fire("agent_before_settle", settled), undefined);
  await pi.fire("message_start", { message: { role: "custom" } });
  equal(await pi.fire("agent_before_settle", settled), undefined);
  await pi.fire("message_start", { message: { role: "user" } });
  equal((await pi.fire("agent_before_settle", settled)).continue, true);
  for (const nestedCall of [{ arguments: editCall.input }, { argumentsBytes: 9031 }]) {
    writeSession(
      { role: "user", content: [{ type: "text", text: "change a.txt" }] },
      { role: "assistant", content: [{ type: "toolCall", id: "call-1", name: "codemode", arguments: { code: "x" } }] },
      { role: "toolResult", toolCallId: "call-1", toolName: "codemode", content: [], isError: false, nestedCalls: { calls: [{ id: "call-1/1", name: "edit", status: "ok", ...nestedCall }] } },
    );
    equal((await startPi({ branch }).fire("agent_before_settle", settled)).continue, true);
  }
});

test("a pi session is found by the id in its header, past a link to a deleted session, in the folder pi was told to use", () => {
  const sessionsDirectory = path.join(homeDirectory, "elsewhere");
  fs.mkdirSync(sessionsDirectory);
  const namedPath = path.join(sessionsDirectory, "named.jsonl");
  fs.writeFileSync(namedPath, `${JSON.stringify({ type: "session", version: 3, id: "named-1", cwd: repository })}\n`);
  fs.symlinkSync(path.join(sessionsDirectory, "gone"), path.join(sessionsDirectory, "1_gone.jsonl"));
  process.env.PI_CODING_AGENT_SESSION_DIR = sessionsDirectory;
  equal(findPiTranscript("named-1", defaultPiSessionsDir()), namedPath);
  delete process.env.PI_CODING_AGENT_SESSION_DIR;
  deepEqual(listPiTranscriptsSince(sessionsDirectory, 0).map((transcript) => transcript.path), [namedPath]);
});
