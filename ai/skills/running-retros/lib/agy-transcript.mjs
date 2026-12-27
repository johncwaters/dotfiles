import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath, pathToFileURL } from "node:url";
import { normalizePayload } from "../../../hooks/agent-payload.mjs";
import { asObject, asText, skillNameAt, transcriptEntries } from "./transcript-lines.ts";

export const AGY_LINE_TYPES = new Set([
  "USER_INPUT",
  "SYSTEM_MESSAGE",
  "PLANNER_RESPONSE",
  "GENERIC",
  "CHECKPOINT",
  "ERROR_MESSAGE",
  "EPHEMERAL_MESSAGE",
  "RUN_COMMAND",
]);
const AGY_TOOL_RESULT_TYPES = new Set(["GENERIC", "RUN_COMMAND"]);
const AGY_TRANSCRIPT_FILES = ["transcript_full.jsonl", "transcript.jsonl"];
const AGY_SLASH_COMMAND = /^\/([\w.-]+)/;
const AGY_STOP_FEEDBACK_PREFIX = "Stop hook blocked termination:";
const AGY_READ_TOOLS = new Set(["read_file", "view_file"]);
const AGY_TIMING_HEADER = /^(?:(?:Created|Completed) At: [^\n]*\n)+/;
const AGY_PRETOOL_HOOK_DENIAL = /^(?:Encountered error in step execution:\s*)?tool call denied by pre-tool hook:\s*([\s\S]*)/;
const AGY_BG_TASK_LAUNCH = /Tool is running as a background task with task id:\s*(\S+)/;
const AGY_BG_TASK_FINISH = /Task id "([^"]+)" finished with result:\n([\s\S]*?)(?:\n<\/SYSTEM_MESSAGE>|$)/g;
const AGY_COMMAND_EXIT_CODE = /^Command exited with code (\d+)\./m;
const TRUNCATED_ESCAPES = { n: "\n", r: "\r", t: "\t", "\"": "\"", "\\": "\\" };
const SQLITE_BUSY_TIMEOUT_MS = 5000;
const SQLITE_READONLY_DIRECTORY = 1544;

export function isAgyEntry(entry) {
  return AGY_LINE_TYPES.has(asText(entry.type)) && typeof entry.step_index === "number";
}

export function isAgyCompaction(entry) {
  return entry.type === "CHECKPOINT" && asText(entry.content).startsWith("# Resuming from a compaction");
}

export function defaultAgyBrainDir() {
  return path.join(os.homedir(), ".gemini", "antigravity-cli", "brain");
}

function agyBrainLocation(transcriptPath) {
  const normalizedPath = path.resolve(transcriptPath);
  const logsDirectory = path.dirname(normalizedPath);
  if (path.basename(logsDirectory) !== "logs") return null;
  const systemDirectory = path.dirname(logsDirectory);
  if (path.basename(systemDirectory) !== ".system_generated") return null;
  const sessionDirectory = path.dirname(systemDirectory);
  const sessionId = path.basename(sessionDirectory);
  if (!sessionId) return null;
  const brainDirectory = path.dirname(sessionDirectory);
  return {
    sessionId,
    brainDirectory,
    databasePath: path.join(path.dirname(brainDirectory), "conversation_summaries.db"),
  };
}

export function agySessionIdFromPath(transcriptPath) {
  return agyBrainLocation(transcriptPath)?.sessionId ?? null;
}

function workspacePathFromUris(workspaceUrisText) {
  let workspaceUris;
  try {
    workspaceUris = JSON.parse(workspaceUrisText);
  } catch {
    return null;
  }
  if (!Array.isArray(workspaceUris)) return null;
  const firstUri = workspaceUris.find((uri) => typeof uri === "string" && uri.length > 0);
  if (!firstUri) return null;
  if (firstUri.startsWith("file://")) {
    try {
      return fileURLToPath(firstUri);
    } catch {
      return null;
    }
  }
  return path.isAbsolute(firstUri) ? firstUri : null;
}

function querySummariesDatabase(databasePath, queryRunner, isImmutable = false) {
  const target = isImmutable ? `${pathToFileURL(databasePath).href}?immutable=1` : databasePath;
  const database = new DatabaseSync(target, { readOnly: true, timeout: SQLITE_BUSY_TIMEOUT_MS });
  try {
    return queryRunner(database);
  } finally {
    database.close();
  }
}

function withSummariesDatabase(databasePath, queryRunner, fallback) {
  if (!fs.existsSync(databasePath)) return fallback;
  try {
    return querySummariesDatabase(databasePath, queryRunner);
  } catch (queryError) {
    if (queryError?.errcode !== SQLITE_READONLY_DIRECTORY) return fallback;
    try {
      return querySummariesDatabase(databasePath, queryRunner, true);
    } catch {
      return fallback;
    }
  }
}

export function agySummaryOf(transcriptPath) {
  const brainLocation = agyBrainLocation(transcriptPath);
  if (!brainLocation) return null;
  return withSummariesDatabase(brainLocation.databasePath, (database) => {
    const summaryRow = database
      .prepare("SELECT workspace_uris, non_top_level FROM conversation_summaries WHERE conversation_id = ?")
      .get(brainLocation.sessionId);
    if (!summaryRow) return null;
    return {
      workspacePath: workspacePathFromUris(asText(summaryRow.workspace_uris)),
      isSubagent: Number(summaryRow.non_top_level) === 1,
    };
  }, null);
}

export function applyAgyDigestMetadata(transcriptPath, digest) {
  const agySessionId = agySessionIdFromPath(transcriptPath);
  if (agySessionId) digest.sessionId = agySessionId;
  if (digest.cwd === null) digest.cwd = agySummaryOf(transcriptPath)?.workspacePath ?? null;
}

function resolveAgyLogFile(sessionDirectory) {
  for (const filename of AGY_TRANSCRIPT_FILES) {
    const transcriptPath = path.join(sessionDirectory, ".system_generated", "logs", filename);
    try {
      const metadata = fs.statSync(transcriptPath);
      if (metadata.isFile()) return { path: transcriptPath, modifiedAtMs: metadata.mtimeMs };
    } catch {
      continue;
    }
  }
  return null;
}

export function findAgyTranscript(sessionId, brainDir) {
  if (!brainDir || !sessionId || /[/\\]/.test(sessionId) || sessionId === "." || sessionId === "..") return null;
  return resolveAgyLogFile(path.join(brainDir, sessionId))?.path ?? null;
}

function listRecentBrainCandidates(brainDir, sinceMs) {
  let brainEntries;
  try {
    brainEntries = fs.readdirSync(brainDir, { withFileTypes: true });
  } catch {
    return [];
  }
  const candidates = [];
  for (const brainEntry of brainEntries) {
    if (!brainEntry.isDirectory()) continue;
    const logFile = resolveAgyLogFile(path.join(brainDir, brainEntry.name));
    if (logFile && logFile.modifiedAtMs >= sinceMs) {
      candidates.push({ sessionId: brainEntry.name, path: logFile.path, modifiedAtMs: logFile.modifiedAtMs });
    }
  }
  return candidates;
}

function filterTopLevelCandidates(brainDir, candidates) {
  const databasePath = path.join(path.dirname(path.resolve(brainDir)), "conversation_summaries.db");
  return withSummariesDatabase(databasePath, (database) => {
    const lookupSubagent = database.prepare("SELECT non_top_level FROM conversation_summaries WHERE conversation_id = ?");
    return candidates.filter((candidate) => Number(lookupSubagent.get(candidate.sessionId)?.non_top_level) !== 1);
  }, candidates);
}

export function listAgyTranscriptsSince(brainDir, sinceMs) {
  if (!brainDir) return [];
  const candidates = listRecentBrainCandidates(brainDir, sinceMs);
  if (candidates.length === 0) return [];
  return filterTopLevelCandidates(brainDir, candidates)
    .map(({ path: transcriptPath, modifiedAtMs }) => ({ path: transcriptPath, modifiedAtMs }));
}

export function createAgyStreamState() {
  return { pendingByStepIndex: new Map(), backgroundTasks: new Map() };
}

function agyRequestText(content) {
  return (/<USER_REQUEST>\n?([\s\S]*?)\n?<\/USER_REQUEST>/.exec(content)?.[1] ?? content).trim();
}

function* agyUserInputEvents(step, line, content) {
  const source = asText(step.source);
  if (source && source !== "USER_EXPLICIT") return;
  const requestText = agyRequestText(content);
  const slashCommandName = requestText.match(AGY_SLASH_COMMAND)?.[1];
  if (requestText) yield { kind: "prompt", text: requestText, line };
  if (slashCommandName) yield { kind: "slashCommand", name: slashCommandName, line };
}

function decodeAgyEntry(entryValue) {
  if (typeof entryValue !== "string") return { isEncoded: false, isStructured: false, decoded: entryValue };
  try {
    const decoded = JSON.parse(entryValue);
    return { isEncoded: true, isStructured: typeof decoded === "string" || (typeof decoded === "object" && decoded !== null), decoded };
  } catch {
    const isTruncatedContainer = entryValue.startsWith("\"") || entryValue.startsWith("[") || entryValue.startsWith("{");
    const decoded = entryValue.startsWith("\"")
      ? entryValue.slice(1).replace(/\\([nrt"\\])/g, (_, escaped) => TRUNCATED_ESCAPES[escaped])
      : entryValue;
    return { isEncoded: isTruncatedContainer, isStructured: isTruncatedContainer, decoded };
  }
}

function decodeAgyArgs(rawArgs) {
  const parsedArgs = asObject(rawArgs);
  if (!parsedArgs) return {};
  const argEntries = Object.entries(parsedArgs);
  if (argEntries.length === 0) return {};
  const decodedEntries = argEntries.map(([argKey, entryValue]) => [argKey, decodeAgyEntry(entryValue)]);
  if (!decodedEntries.every(([, decodedEntry]) => decodedEntry.isEncoded) || !decodedEntries.some(([, decodedEntry]) => decodedEntry.isStructured)) return parsedArgs;
  return Object.fromEntries(decodedEntries.map(([argKey, decodedEntry]) => [argKey, decodedEntry.decoded]));
}

function* agyToolCallEvents(step, line, streamState) {
  const toolCalls = Array.isArray(step.tool_calls) ? step.tool_calls : [];
  const baseStepIndex = typeof step.step_index === "number" ? step.step_index : null;
  for (const [callIndex, toolCall] of toolCalls.entries()) {
    const parsedCall = asObject(toolCall) ?? {};
    const id = `${baseStepIndex ?? ""}:${callIndex}`;
    const normalized = normalizePayload({ toolCall: { name: parsedCall.name, args: decodeAgyArgs(parsedCall.args) } }, "agy");
    const toolName = asText(normalized.tool_name);
    const input = asObject(normalized.tool_input) ?? {};
    const skillName = AGY_READ_TOOLS.has(parsedCall.name)
      ? skillNameAt(asText(input.file_path) || asText(input.Path) || JSON.stringify(input))
      : undefined;
    if (skillName) yield { kind: "skillRun", name: skillName, line };
    if (baseStepIndex !== null) streamState.pendingByStepIndex.set(baseStepIndex + 1 + callIndex, { id, toolName });
    yield { kind: "toolUse", id, name: toolName, input, line };
  }
}

function agyToolResult(step, pendingCall, content) {
  const strippedContent = content.replace(AGY_TIMING_HEADER, "");
  const errorText = asText(step.error).trim();
  const denialSource = errorText || strippedContent.trim();
  const hookDenial = step.status === "ERROR" ? AGY_PRETOOL_HOOK_DENIAL.exec(denialSource) : null;
  if (hookDenial) {
    const label = pendingCall.toolName ? `PreToolUse:${pendingCall.toolName}` : "PreToolUse";
    return { text: `${label} hook error: ${hookDenial[1].trim()}`, isError: true };
  }
  if (typeof step.exit_code === "number" && step.exit_code !== 0) {
    return { text: `Exit code ${step.exit_code}\n${strippedContent}`, isError: true };
  }
  if (step.status === "ERROR" || step.status === "CANCELED") {
    return { text: strippedContent || errorText, isError: true };
  }
  return { text: strippedContent, isError: false };
}

function* agySystemMessageEvents(line, content, streamState) {
  if (content.includes(AGY_STOP_FEEDBACK_PREFIX)) yield { kind: "stopFeedback", text: content, line };
  for (const completion of content.matchAll(AGY_BG_TASK_FINISH)) {
    const taskId = completion[1];
    const backgroundCall = streamState.backgroundTasks.get(taskId);
    if (!backgroundCall) continue;
    streamState.backgroundTasks.delete(taskId);
    yield { kind: "taskNotification", toolUseId: backgroundCall.id, line };
    const resultBody = completion[2];
    const exitCodeMatch = AGY_COMMAND_EXIT_CODE.exec(resultBody);
    const exitCode = exitCodeMatch ? Number(exitCodeMatch[1]) : 0;
    const isError = exitCode !== 0;
    yield { kind: "toolResult", toolUseId: backgroundCall.id, text: isError ? `Exit code ${exitCode}\n${resultBody}` : resultBody, isError, line };
  }
}

export function* agyStepEvents(step, line, streamState) {
  const content = asText(step.content);
  if (step.type === "USER_INPUT") {
    streamState.pendingByStepIndex.clear();
    yield* agyUserInputEvents(step, line, content);
    return;
  }
  if (step.type === "SYSTEM_MESSAGE") {
    yield* agySystemMessageEvents(line, content, streamState);
    return;
  }
  if (step.type === "PLANNER_RESPONSE") {
    if (step.status === "CANCELED") return;
    streamState.pendingByStepIndex.clear();
    if (content.trim()) yield { kind: "reply", text: content, line };
    yield* agyToolCallEvents(step, line, streamState);
    return;
  }
  if (!AGY_TOOL_RESULT_TYPES.has(step.type) || typeof step.step_index !== "number") return;
  const pendingCall = streamState.pendingByStepIndex.get(step.step_index);
  if (!pendingCall) return;
  streamState.pendingByStepIndex.delete(step.step_index);
  const toolResult = agyToolResult(step, pendingCall, content);
  const backgroundLaunch = AGY_BG_TASK_LAUNCH.exec(toolResult.text);
  if (backgroundLaunch) streamState.backgroundTasks.set(backgroundLaunch[1], pendingCall);
  yield { kind: "toolResult", toolUseId: pendingCall.id, text: toolResult.text, isError: toolResult.isError, line };
}

export async function* agyTranscriptEvents(transcriptPath) {
  const streamState = createAgyStreamState();
  let line = 0;
  for await (const step of transcriptEntries(transcriptPath)) {
    line += 1;
    if (step) yield* agyStepEvents(step, line, streamState);
  }
}
