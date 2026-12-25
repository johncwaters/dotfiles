import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { declaredAgent, isCodexSessionAttended, normalizePayload } from "./agent-payload.mjs";

export const SPAWN_TOOLS = new Set(["Agent", "Task"]);
export const RAW_COMMIT_DENIAL_OPENING = "Raw `git commit` and `git push` are denied outside /landing";

export const COMMAND_START = String.raw`(?:^|[;&|({!\x60]|\$\(|\b(?:then|do|else)\b|\b(?:ba|z|da)?sh\s+(?:-\S+\s+)*-c\s+)`;
export const COMMAND_WRAPPERS = String.raw`(?:[A-Za-z_]\w*=\S*\s+|(?:\S*/)?(?:xargs|time|sudo|nice|nohup|exec|command|env|timeout|stdbuf|eval|watch|npx|bunx|npm\s+(?:exec|x)|bun\s+x|pnpm\s+dlx|yarn\s+dlx)(?:\s+(?:-[A-Za-z]\s+[^-\s]\S*|-\S+|\S+=\S*|\d+\S*))*\s+)*`;

export function gitEnvironmentWithoutOverrides(environment = process.env) {
  return Object.fromEntries(Object.entries(environment).filter(([variableName]) =>
    !variableName.startsWith("GIT_CONFIG") && !["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"].includes(variableName)));
}

export function isAttendedMainLoopCall(payload) {
  if (payload.agent_id) return false;
  if (payload.agent === "codex") return isCodexSessionAttended(payload.transcript_path);
  if (payload.agent === "agy") return true;
  return process.env.CLAUDE_CODE_SESSION_ATTENDED === "1";
}

export function nearestExistingDirectory(filePath) {
  let candidate = path.dirname(filePath);
  while (!fs.existsSync(candidate) && candidate !== path.dirname(candidate)) candidate = path.dirname(candidate);
  return candidate;
}

export function allow() {
  process.exit(0);
}

let payloadAgent = declaredAgent();
let payloadEventName = "";
let payloadToolName = "";
let hookDecision = "allow";

const HOOK_DURATION_LOG_CAP_BYTES = 5 * 1024 * 1024;

function hookDurationLogPath() {
  const configuredStateHome = process.env.XDG_STATE_HOME;
  const stateHome = configuredStateHome && path.isAbsolute(configuredStateHome) ? configuredStateHome : path.join(os.homedir(), ".local", "state");
  return path.join(stateHome, "dotfiles", "hook-durations.tsv");
}

function appendHookDurationRow(decision) {
  try {
    const logPath = hookDurationLogPath();
    if (!fs.existsSync(path.dirname(logPath))) return;
    if ((fs.statSync(logPath, { throwIfNoEntry: false })?.size ?? 0) > HOOK_DURATION_LOG_CAP_BYTES) fs.renameSync(logPath, `${logPath}.1`);
    const fields = [new Date().toISOString(), path.basename(process.argv[1] ?? ""), payloadAgent, payloadEventName, payloadToolName, decision, Math.round(performance.now()), process.pid];
    fs.appendFileSync(logPath, `${fields.map((field) => String(field).replace(/\s+/g, " ")).join("\t")}\n`);
  } catch {
    return;
  }
}

function isHookEntryPoint() {
  try {
    return Boolean(process.argv[1]) && path.dirname(fs.realpathSync(process.argv[1])) === path.dirname(fs.realpathSync(fileURLToPath(import.meta.url)));
  } catch {
    return false;
  }
}

if (isHookEntryPoint()) {
  appendHookDurationRow("started");
  process.on("exit", () => appendHookDurationRow(hookDecision));
}

export function readPayload() {
  try {
    const payload = normalizePayload(JSON.parse(fs.readFileSync(0, "utf8")), declaredAgent());
    payloadAgent = payload?.agent ?? declaredAgent();
    payloadEventName = typeof payload?.hook_event_name === "string" ? payload.hook_event_name : "";
    payloadToolName = typeof payload?.tool_name === "string" ? payload.tool_name : "";
    return payload;
  } catch {
    return null;
  }
}

function decidePreToolUse(permissionDecision, reason) {
  hookDecision = permissionDecision;
  if (payloadAgent === "agy") {
    const decision = permissionDecision === "ask" ? "force_ask" : permissionDecision;
    process.stdout.write(JSON.stringify({ decision, reason }));
    process.exit(0);
  }
  process.stdout.write(
    JSON.stringify({
      hookSpecificOutput: {
        hookEventName: "PreToolUse",
        permissionDecision,
        permissionDecisionReason: reason,
      },
    }),
  );
  process.exit(0);
}

export function blockStop(reason) {
  hookDecision = "block";
  process.stdout.write(JSON.stringify({ decision: payloadAgent === "agy" ? "continue" : "block", reason }));
  process.exit(0);
}

export function denyPreToolUse(reason) {
  decidePreToolUse("deny", reason);
}

export function askPreToolUse(reason) {
  decidePreToolUse("ask", reason);
}

export function denyPermissionRequest(message) {
  hookDecision = "deny";
  process.stdout.write(JSON.stringify({ hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "deny", message } } }));
  process.exit(0);
}

export function emitPostToolText(text, { result: toolOutput }) {
  if (payloadAgent === "agy") {
    const canAppend = text !== "" && typeof toolOutput === "string";
    process.stdout.write(JSON.stringify(canAppend ? { overwriteResult: `${toolOutput}\n\n${text}` } : {}));
    return;
  }
  if (!text) return;
  process.stdout.write(JSON.stringify({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: text } }));
}

export function emitSessionStartText(text, agent = payloadAgent) {
  if (!text) return;
  if (agent === "agy") {
    process.stdout.write(JSON.stringify({ injectSteps: [{ systemMessage: { systemMessage: text } }] }));
    return;
  }
  process.stdout.write(`${text}\n`);
}
