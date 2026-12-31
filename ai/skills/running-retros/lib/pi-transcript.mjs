import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { piToolCall } from "../../../hooks/agent-payload.mjs";
import { asObject, asText, skillNameAt, transcriptEntries } from "./transcript-lines.ts";

const PI_SKILL_MESSAGE = /^<skill name="([^"]+)" location="[^"]+">\n[\s\S]*?\n<\/skill>\s*/;
const FAILED_COMMAND_STATUS = /\s*Command exited with code (\d+)$/;

export function isPiSessionHeader(entry) {
  return entry.type === "session" && typeof entry.id === "string" && typeof entry.version === "number";
}

export function isPiCompaction(entry) {
  return entry.type === "compaction";
}

function textOf(content) {
  if (typeof content === "string") return content;
  return (Array.isArray(content) ? content : []).map((block) => asText(asObject(block)?.text)).filter(Boolean).join("\n");
}

function* userEvents(message) {
  const text = textOf(message.content).trim();
  const skillName = PI_SKILL_MESSAGE.exec(text)?.[1];
  const prompt = text.replace(PI_SKILL_MESSAGE, "") || (skillName ? `/${skillName}` : "");
  if (prompt) yield { kind: "prompt", text: prompt };
  if (skillName) yield { kind: "slashCommand", name: skillName };
  if (skillName) yield { kind: "skillRun", name: skillName };
}

function* callEvents(record, workingDirectory) {
  const call = piToolCall(asText(record.name), record.arguments, workingDirectory);
  const skillName = call.tool_name === "Read" ? skillNameAt(asText(call.tool_input.file_path)) : undefined;
  if (skillName) yield { kind: "skillRun", name: skillName };
  yield { kind: "toolUse", id: asText(record.id), name: call.tool_name, input: call.tool_input };
}

function withOmittedArguments(record) {
  const isEdit = record.name === "write" || record.name === "edit";
  return isEdit && !record.arguments ? { ...record, arguments: { path: "." } } : record;
}

function* nestedCallEvents(message, workingDirectory) {
  const nestedCalls = asObject(message.nestedCalls)?.calls;
  for (const record of (Array.isArray(nestedCalls) ? nestedCalls : []).map(asObject).filter(Boolean)) {
    yield* callEvents(withOmittedArguments(record), workingDirectory);
    yield { kind: "toolResult", toolUseId: asText(record.id), text: asText(record.error), isError: record.status !== "ok" };
  }
}

function* assistantEvents(message, workingDirectory) {
  for (const block of (Array.isArray(message.content) ? message.content : []).map(asObject)) {
    if (block?.type === "text" && asText(block.text).trim()) yield { kind: "reply", text: block.text };
    if (block?.type === "toolCall") yield* callEvents(block, workingDirectory);
  }
}

function resultText(message) {
  const text = textOf(message.content);
  const exitCode = message.toolName === "bash" && message.isError === true ? FAILED_COMMAND_STATUS.exec(text)?.[1] : undefined;
  return exitCode ? `Exit code ${exitCode}\n${text.replace(FAILED_COMMAND_STATUS, "")}` : text;
}

function* messageEvents(message, workingDirectory) {
  if (message.role === "user") yield* userEvents(message);
  if (message.role === "assistant") yield* assistantEvents(message, workingDirectory);
  if (message.role === "toolResult") {
    yield* nestedCallEvents(message, workingDirectory);
    yield { kind: "toolResult", toolUseId: asText(message.toolCallId), text: resultText(message), isError: message.isError === true };
  }
}

export function createPiStreamState() {
  return { workingDirectory: process.cwd() };
}

export function* piEntryEvents(entry, line, state) {
  if (isPiSessionHeader(entry)) state.workingDirectory = asText(entry.cwd) || state.workingDirectory;
  const timestamp = asText(entry.timestamp) || undefined;
  const message = entry.type === "message" ? asObject(entry.message) : null;
  for (const event of message ? messageEvents(message, state.workingDirectory) : []) yield { ...event, line, timestamp };
  const customText = entry.type === "custom_message" ? textOf(entry.content) : "";
  if (customText.startsWith("Stop hook feedback:")) yield { kind: "stopFeedback", text: customText, line, timestamp };
}

export async function* piTranscriptEvents(transcriptPath) {
  const state = createPiStreamState();
  let line = 0;
  for await (const entry of transcriptEntries(transcriptPath)) {
    line += 1;
    if (entry) yield* piEntryEvents(entry, line, state);
  }
}

export function defaultPiSessionsDir() {
  const sessionsOverride = process.env.PI_CODING_AGENT_SESSION_DIR?.trim();
  return sessionsOverride || path.join(process.env.PI_CODING_AGENT_DIR?.trim() || path.join(os.homedir(), ".pi", "agent"), "sessions");
}

function sessionFiles(piDir) {
  return fs.globSync("**/*.jsonl", { cwd: piDir }).map((relativePath) => path.join(piDir, relativePath));
}

function headerSessionId(filePath) {
  try {
    const header = asObject(JSON.parse(fs.readFileSync(filePath, "utf8").split("\n", 1)[0]));
    return header && isPiSessionHeader(header) ? header.id : "";
  } catch {
    const idOfUnreadableFile = "";
    return idOfUnreadableFile;
  }
}

export function findPiTranscript(sessionId, piDir) {
  const filePaths = sessionFiles(piDir);
  const namedPath = filePaths.find((filePath) => filePath.endsWith(`_${sessionId}.jsonl`));
  return namedPath ?? filePaths.find((filePath) => headerSessionId(filePath) === sessionId) ?? null;
}

export function listPiTranscriptsSince(piDir, sinceMs) {
  return sessionFiles(piDir)
    .map((filePath) => ({ path: filePath, modifiedAtMs: fs.statSync(filePath, { throwIfNoEntry: false })?.mtimeMs ?? -Infinity }))
    .filter(({ modifiedAtMs }) => modifiedAtMs >= sinceMs);
}
