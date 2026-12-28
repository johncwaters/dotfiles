import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { normalizePayload, splitPatch } from "../../../hooks/agent-payload.mjs";
import { asObject, asText, skillNameAt, transcriptEntries } from "./transcript-lines.ts";

export { skillNameAt };

const FIRST_LINE_CHUNK_BYTES = 8192;
const FIRST_LINE_MAX_BYTES = 256 * 1024;
const SCRIPT_TOKEN_SEPARATORS = /[\s"'`]+/;
const CODEX_SKILL_MESSAGE = /^<skill>\s*<name>([^<]+)<\/name>/;
const CODEX_SYNTHETIC_PROMPT = /^(?:# AGENTS\.md instructions|<environment_context>|<skill>|<user_instructions>|<turn_aborted>)/;
const CODEX_INNER_TOOL_CALL = /\btools\.(exec_command|apply_patch)\(/g;
const JS_STRING_ESCAPES = { n: "\n", t: "\t", r: "\r", b: "\b", f: "\f", v: "\v", 0: "\0" };

function readStringLiteral(source, startIndex) {
  const quote = source[startIndex];
  if (!["\"", "'", "`"].includes(quote)) return null;
  let literal = "";
  for (let index = startIndex + 1; index < source.length; index++) {
    const character = source[index];
    if (character === quote) return literal;
    if (quote === "`" && character === "$" && source[index + 1] === "{") return null;
    if (character !== "\\") {
      literal += character;
      continue;
    }
    const escaped = source[++index];
    const unicodeEscape = escaped === "u" ? /^[0-9a-fA-F]{4}/.exec(source.slice(index + 1)) : null;
    if (unicodeEscape) {
      literal += String.fromCharCode(Number.parseInt(unicodeEscape[0], 16));
      index += 4;
      continue;
    }
    literal += JS_STRING_ESCAPES[escaped] ?? escaped;
  }
  return null;
}

function readStringArgument(script, valueStart) {
  const literal = readStringLiteral(script, valueStart);
  if (literal !== null) return literal;
  const identifier = /^[A-Za-z_$][\w$]*/.exec(script.slice(valueStart))?.[0];
  if (!identifier) return null;
  const binding = new RegExp(`\\b(?:const|let|var)\\s+${identifier.replace(/\$/g, "\\$")}\\s*=\\s*`).exec(script);
  return binding ? readStringLiteral(script, binding.index + binding[0].length) : null;
}

function* codexInnerToolCalls(script) {
  for (const call of script.matchAll(CODEX_INNER_TOOL_CALL)) {
    const argumentsStart = call.index + call[0].length;
    if (call[1] === "apply_patch") {
      const patch = readStringArgument(script, script.slice(argumentsStart).search(/\S/) + argumentsStart);
      if (patch !== null) yield { name: "apply_patch", input: { input: patch } };
      continue;
    }
    const commandKey = /^\s*\{\s*(["']?)cmd\1\s*:\s*/.exec(script.slice(argumentsStart));
    const command = commandKey ? readStringArgument(script, argumentsStart + commandKey[0].length) : null;
    if (command !== null) yield { name: "exec_command", input: { cmd: command } };
  }
}

function* codexScriptSkillRuns(script) {
  for (const scriptToken of script.split(SCRIPT_TOKEN_SEPARATORS)) {
    const skillName = skillNameAt(scriptToken);
    if (skillName) yield { kind: "skillRun", name: skillName };
  }
}

function parsedArguments(argumentText) {
  try {
    return asObject(JSON.parse(argumentText)) ?? {};
  } catch {
    return { input: argumentText };
  }
}

function patchedFilePaths(patch, workingDirectory) {
  return (splitPatch(patch) ?? []).flatMap((patchFile) => [...new Set([patchFile.sourcePath, patchFile.file_path])].map((filePath) => path.resolve(workingDirectory, filePath)));
}

function* codexToolEvents(id, name, input, workingDirectory) {
  if (["exec_command", "shell", "local_shell"].includes(name)) {
    const command = Array.isArray(input.command) ? input.command.join(" ") : asText(input.cmd) || asText(input.command);
    const skillName = skillNameAt(command);
    if (skillName) yield { kind: "skillRun", name: skillName };
    yield { kind: "toolUse", id, name: "Bash", input: { command } };
    return;
  }
  if (name === "apply_patch") {
    for (const filePath of patchedFilePaths(asText(input.input) || asText(input.patch), workingDirectory)) {
      yield { kind: "toolUse", id, name: "Edit", input: { file_path: filePath } };
    }
    return;
  }
  const normalized = normalizePayload({ tool_name: name, tool_input: input }, "codex");
  yield { kind: "toolUse", id, name: asText(normalized.tool_name), input: asObject(normalized.tool_input) ?? {} };
}

function* codexUserMessageEvents(message) {
  for (const block of Array.isArray(message.content) ? message.content : []) {
    const text = asText(asObject(block)?.text).trim();
    if (text && !CODEX_SYNTHETIC_PROMPT.test(text)) yield { kind: "prompt", text };
    const skillName = text.match(CODEX_SKILL_MESSAGE)?.[1]?.trim();
    if (skillName) yield { kind: "skillRun", name: skillName };
  }
}

function codexOutputText(output) {
  if (typeof output === "string") return output;
  if (Array.isArray(output)) return output.map((block) => asText(asObject(block)?.text)).join("\n");
  return asText(asObject(output)?.content);
}

function* codexEntryEvents(entry, item, workingDirectory) {
  const callId = asText(item.call_id);
  if (item.type === "message" && item.role === "user") yield* codexUserMessageEvents(item);
  if (item.type === "function_call") yield* codexToolEvents(callId, asText(item.name), parsedArguments(asText(item.arguments)), workingDirectory);
  if (item.type === "custom_tool_call" && item.name === "exec") {
    yield* codexScriptSkillRuns(asText(item.input));
    for (const innerCall of codexInnerToolCalls(asText(item.input))) yield* codexToolEvents(callId, innerCall.name, innerCall.input, workingDirectory);
  }
  if (item.type === "custom_tool_call" && item.name !== "exec") yield* codexToolEvents(callId, asText(item.name), { input: asText(item.input) }, workingDirectory);
  if (item.type === "function_call_output" || item.type === "custom_tool_call_output") {
    yield { kind: "toolResult", toolUseId: callId, text: codexOutputText(item.output), isError: false };
  }
}

export function defaultCodexSessionsDir() {
  const codexHome = process.env.CODEX_HOME?.trim() || path.join(os.homedir(), ".codex");
  return path.join(codexHome, "sessions");
}

function directoryEntries(directory) {
  try {
    return fs.readdirSync(directory, { withFileTypes: true });
  } catch {
    return [];
  }
}

function fileModifiedAtMs(filePath) {
  try {
    const metadata = fs.statSync(filePath);
    return metadata.isFile() ? metadata.mtimeMs : null;
  } catch {
    return null;
  }
}

function walkJsonlFiles(rootDirectory) {
  const results = [];
  const pending = [rootDirectory];
  while (pending.length > 0) {
    const current = pending.pop();
    for (const entry of directoryEntries(current)) {
      const fullPath = path.join(current, entry.name);
      if (entry.isDirectory()) {
        pending.push(fullPath);
        continue;
      }
      if (!entry.isFile() || !entry.name.endsWith(".jsonl")) continue;
      const modifiedAtMs = fileModifiedAtMs(fullPath);
      if (modifiedAtMs !== null) results.push({ filePath: fullPath, modifiedAtMs });
    }
  }
  return results;
}

function readFirstJsonLine(filePath) {
  let descriptor;
  try {
    descriptor = fs.openSync(filePath, "r");
    const buffer = Buffer.alloc(FIRST_LINE_CHUNK_BYTES);
    let collected = "";
    let offset = 0;
    while (offset < FIRST_LINE_MAX_BYTES) {
      const bytesRead = fs.readSync(descriptor, buffer, 0, buffer.length, offset);
      if (bytesRead <= 0) break;
      collected += buffer.toString("utf8", 0, bytesRead);
      const newlineIndex = collected.indexOf("\n");
      if (newlineIndex >= 0) {
        collected = collected.slice(0, newlineIndex);
        break;
      }
      offset += bytesRead;
    }
    const trimmed = collected.trim();
    return trimmed ? asObject(JSON.parse(trimmed)) : null;
  } catch {
    return null;
  } finally {
    if (descriptor !== undefined) fs.closeSync(descriptor);
  }
}

function isCodexSubagentRollout(filePath) {
  const firstEntry = readFirstJsonLine(filePath);
  if (firstEntry?.type !== "session_meta") return false;
  const payload = asObject(firstEntry.payload);
  if (!payload) return false;
  if (typeof payload.parent_thread_id === "string" && payload.parent_thread_id.trim()) return true;
  return asObject(payload.source)?.subagent !== undefined;
}

export function findCodexTranscript(sessionId, codexDir) {
  if (!sessionId || !codexDir || /[/\\]/.test(sessionId)) return null;
  const exactName = `${sessionId}.jsonl`;
  const suffixedName = `-${sessionId}.jsonl`;
  const matches = walkJsonlFiles(codexDir).filter(({ filePath }) => {
    const name = path.basename(filePath);
    return name === exactName || name.endsWith(suffixedName);
  });
  if (matches.length === 0) return null;
  matches.sort((first, second) => second.modifiedAtMs - first.modifiedAtMs || first.filePath.localeCompare(second.filePath));
  return matches[0].filePath;
}

export function listCodexTranscriptsSince(codexDir, sinceMs) {
  if (!codexDir || !Number.isFinite(sinceMs)) return [];
  return walkJsonlFiles(codexDir)
    .filter(({ filePath, modifiedAtMs }) => modifiedAtMs >= sinceMs && !isCodexSubagentRollout(filePath))
    .map(({ filePath, modifiedAtMs }) => ({ path: filePath, modifiedAtMs }));
}

export function createCodexStreamState() {
  return { workingDirectory: process.cwd() };
}

export function* codexStepEvents(entry, line, state) {
  const item = asObject(entry?.payload);
  if (!item) return;
  if ((entry.type === "turn_context" || entry.type === "session_meta") && typeof item.cwd === "string") {
    state.workingDirectory = item.cwd;
  }
  if (entry.type !== "response_item") return;
  const timestamp = asText(entry.timestamp) || undefined;
  for (const event of codexEntryEvents(entry, item, state.workingDirectory)) {
    yield timestamp ? { ...event, line, timestamp } : { ...event, line };
  }
}

export async function* codexRolloutEvents(transcriptPath) {
  const state = createCodexStreamState();
  let line = 0;
  for await (const entry of transcriptEntries(transcriptPath)) {
    line += 1;
    yield* codexStepEvents(entry, line, state);
  }
}
