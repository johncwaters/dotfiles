import { spawn } from "node:child_process";
import { once } from "node:events";
import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { PI_TOOL_ARGUMENTS, piToolCall } from "../hooks/agent-payload.mjs";

const DEFAULT_TIMEOUT_SECONDS = 60;
const REFUSING_EXIT_CODE = 2;
const CONTEXT_LIMIT = 10_000;
const NODE_HOOK = /^node \S+\.mjs(?: [^|;&<>]*)?$/;
const CONFIRM_TIMEOUT_MS = 10 * 60 * 1000;
const ALLOWED = { decision: "allow", reason: "", context: "" };
const DECISION_RANK = { allow: 0, ask: 1, deny: 2 };
const SESSION_START_SOURCES = { startup: "startup", new: "clear", resume: "resume", fork: "resume" };

function isMatch(matcher, matchedText) {
  if (!matcher || matcher === "*") return true;
  if (/^[\w\s|,-]+$/.test(matcher)) return matcher.split(/[|,]/).some((exactName) => exactName.trim() === matchedText);
  return new RegExp(matcher).test(matchedText);
}

function declaringPi(command) {
  return NODE_HOOK.test(command) && !command.includes("--agent=") ? `${command} --agent=pi` : command;
}

function hookCommandsFor(hookEventName, matchedText = "") {
  const settingsPath = join(homedir(), ".claude", "settings.json");
  if (!existsSync(settingsPath)) return [];
  const matcherGroups = JSON.parse(readFileSync(settingsPath, "utf8")).hooks?.[hookEventName] ?? [];
  return matcherGroups
    .filter((matcherGroup) => isMatch(matcherGroup.matcher, matchedText))
    .flatMap((matcherGroup) => matcherGroup.hooks)
    .filter((handler) => handler.type === "command" && typeof handler.command === "string")
    .map((handler) => ({
      command: Array.isArray(handler.args) ? handler.command : declaringPi(handler.command),
      commandArguments: Array.isArray(handler.args) ? handler.args : null,
      timeoutMs: (handler.timeout ?? DEFAULT_TIMEOUT_SECONDS) * 1000,
    }));
}

function parsedReply(stdout) {
  try {
    return JSON.parse(stdout);
  } catch {
    return null;
  }
}

function outcomeOf(hookEventName, { exitCode, stdout, stderr }) {
  if (exitCode === REFUSING_EXIT_CODE) return { ...ALLOWED, decision: "deny", reason: stderr.trim() };
  if (exitCode !== 0) return ALLOWED;
  const reply = parsedReply(stdout);
  if (!reply) return hookEventName === "SessionStart" ? { ...ALLOWED, context: stdout.trim() } : ALLOWED;
  const { permissionDecision, permissionDecisionReason = "", additionalContext = "" } = reply.hookSpecificOutput ?? {};
  if (reply.decision === "block") return { decision: "deny", reason: reply.reason ?? "", context: additionalContext };
  const decision = Object.hasOwn(DECISION_RANK, permissionDecision ?? "") ? permissionDecision : "allow";
  return { decision, reason: permissionDecisionReason, context: additionalContext };
}

function killGroup(groupId) {
  try {
    process.kill(-groupId, "SIGKILL");
  } catch (error) {
    return error.code;
  }
  return "";
}

function startHook({ command, commandArguments, timeoutMs }, payload, { isAttended, stdio }) {
  const env = { ...process.env, CLAUDE_CODE_SESSION_ATTENDED: isAttended ? "1" : "0" };
  const options = { cwd: payload.cwd, detached: true, env, stdio, timeout: timeoutMs, killSignal: "SIGKILL" };
  return commandArguments ? spawn(command, commandArguments, options) : spawn("sh", ["-c", command], options);
}

async function runHook(hookCommand, payload, isAttended) {
  const outputFolder = mkdtempSync(join(tmpdir(), "pi-hook-"));
  const outputPaths = [join(outputFolder, "stdout"), join(outputFolder, "stderr")];
  const outputFiles = outputPaths.map((outputPath) => openSync(outputPath, "w", 0o600));
  try {
    const hookProcess = startHook(hookCommand, payload, { isAttended, stdio: ["pipe", ...outputFiles] });
    const ignoreHookThatExitsUnread = () => undefined;
    hookProcess.stdin.on("error", ignoreHookThatExitsUnread);
    hookProcess.stdin.end(JSON.stringify(payload));
    const [exitCode, killingSignal] = await once(hookProcess, "exit");
    if (killingSignal) killGroup(hookProcess.pid);
    const [stdout, stderr] = outputPaths.map((outputPath) => readFileSync(outputPath, "utf8"));
    return outcomeOf(payload.hook_event_name, { exitCode, stdout, stderr });
  } catch {
    return ALLOWED;
  } finally {
    outputFiles.forEach((outputFile) => closeSync(outputFile));
    rmSync(outputFolder, { recursive: true, force: true });
  }
}

function capped(text) {
  if (text.length <= CONTEXT_LIMIT) return text;
  const preview = text.slice(0, CONTEXT_LIMIT);
  try {
    const fullTextPath = join(mkdtempSync(join(tmpdir(), "pi-hook-output-")), "output.txt");
    writeFileSync(fullTextPath, text, { mode: 0o600 });
    return `${preview}\n[cut at ${CONTEXT_LIMIT} characters; full text in ${fullTextPath}]`;
  } catch {
    return `${preview}\n[cut at ${CONTEXT_LIMIT} characters]`;
  }
}

function mismatchedTools(tools) {
  return tools
    .filter((tool) => tool.sourceInfo?.source === "builtin" && Object.hasOwn(PI_TOOL_ARGUMENTS, tool.name))
    .filter((tool) => PI_TOOL_ARGUMENTS[tool.name].some((argumentName) => !Object.hasOwn(tool.parameters?.properties ?? {}, argumentName)))
    .map((tool) => tool.name);
}

function joined(texts) {
  return texts.filter(Boolean).join("\n\n");
}

function strongestDecision(outcomes) {
  const ranks = outcomes.map((outcome) => DECISION_RANK[outcome.decision]);
  return Object.keys(DECISION_RANK)[Math.max(0, ...ranks)];
}

async function runHooks(hookEventName, session, eventFields = {}) {
  try {
    const payload = {
      hook_event_name: hookEventName,
      session_id: session.sessionManager.getSessionId(),
      transcript_path: session.sessionManager.getSessionFile() ?? "",
      cwd: session.cwd,
      ...eventFields,
    };
    const hookCommands = hookCommandsFor(hookEventName, eventFields.tool_name ?? eventFields.source);
    const outcomes = await Promise.all(hookCommands.map((hookCommand) => runHook(hookCommand, payload, session.hasUI)));
    const decision = strongestDecision(outcomes);
    return {
      decision,
      reason: joined(outcomes.filter((outcome) => outcome.decision === decision).map((outcome) => capped(outcome.reason))),
      context: joined(outcomes.map((outcome) => capped(outcome.context))),
    };
  } catch (error) {
    if (session.hasUI) session.ui.notify(`dotfiles hooks did not run for ${hookEventName}: ${error.message}`, "warning");
    return ALLOWED;
  }
}

function lastReply(session) {
  const lastAssistantEntry = session.sessionManager.getBranch().findLast((entry) => entry.type === "message" && entry.message.role === "assistant");
  return lastAssistantEntry?.message.content.map((block) => (block.type === "text" ? block.text : "")).join("");
}

async function isRefused(outcome, toolName, session) {
  if (outcome.decision !== "ask") return outcome.decision === "deny";
  return !session.hasUI || !(await session.ui.confirm(`Allow ${toolName}?`, outcome.reason, { timeout: CONFIRM_TIMEOUT_MS }));
}

export default function bridgeHooks(pi) {
  let sessionStart = null;
  let wasSentBack = false;
  let heldNestedNotes = [];

  async function takeSessionNotes() {
    const pendingStart = sessionStart;
    sessionStart = null;
    return (await pendingStart)?.context ?? "";
  }

  pi.on("session_start", ({ reason }, session) => {
    const changedTools = mismatchedTools(pi.getAllTools());
    if (changedTools.length > 0 && session.hasUI) session.ui.notify(`dotfiles hooks may misread these pi tools, whose arguments changed: ${changedTools.join(", ")}`, "warning");
    const source = SESSION_START_SOURCES[reason];
    if (source) sessionStart = runHooks("SessionStart", session, { source });
  });

  pi.on("session_compact", (_event, session) => {
    sessionStart = runHooks("SessionStart", session, { source: "compact" });
  });

  pi.on("message_start", ({ message }) => {
    if (message.role === "user") wasSentBack = false;
  });

  pi.on("before_agent_start", async () => {
    const content = await takeSessionNotes();
    return content ? { message: { customType: "dotfiles-session-start", content, display: false } } : undefined;
  });

  pi.on("tool_call", async ({ toolName, toolCallId, input }, session) => {
    const claudeCall = piToolCall(toolName, input, session.cwd);
    const outcome = await runHooks("PreToolUse", session, { ...claudeCall, tool_use_id: toolCallId });
    if (!(await isRefused(outcome, toolName, session))) return undefined;
    return { block: true, reason: `PreToolUse:${claudeCall.tool_name} hook error: ${outcome.reason}` };
  });

  pi.on("tool_result", async ({ toolName, toolCallId, parentToolCallId, input, content, isError }, session) => {
    const postToolFields = { ...piToolCall(toolName, input, session.cwd), tool_use_id: toolCallId };
    const outcome = isError ? ALLOWED : await runHooks("PostToolUse", session, postToolFields);
    if (parentToolCallId) {
      heldNestedNotes.push(outcome.reason, outcome.context);
      return undefined;
    }
    const nestedNotes = heldNestedNotes;
    heldNestedNotes = [];
    const text = joined([await takeSessionNotes(), ...nestedNotes, outcome.reason, outcome.context]);
    return text ? { content: [...content, { type: "text", text }] } : undefined;
  });

  pi.on("agent_before_settle", async (settlement, session) => {
    if (settlement.outcome !== "completed") return undefined;
    const verdict = await runHooks("Stop", session, { stop_hook_active: wasSentBack, last_assistant_message: lastReply(session) });
    if (verdict.decision !== "deny" || wasSentBack) return undefined;
    wasSentBack = true;
    const feedback = { type: "custom_message", customType: "dotfiles-stop", content: `Stop hook feedback:\n${verdict.reason}`, display: true };
    return { entries: [...settlement.entries, feedback], continue: true };
  });

  pi.on("session_shutdown", async ({ reason }, session) => {
    if (reason !== "reload") await runHooks("SessionEnd", session);
  });
}
