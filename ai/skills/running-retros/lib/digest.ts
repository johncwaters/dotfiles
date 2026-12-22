import { spawnSync } from "node:child_process";
import type { SpawnSyncReturns } from "node:child_process";
import { createReadStream, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { basename, isAbsolute, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { specArchiveDirectory, specsDirectory } from "../../specifying/lib/spec-store.ts";

export type IncidentKind =
  | "correction"
  | "interrupt"
  | "permission-denial"
  | "hook-denial"
  | "tool-error"
  | "repeated-failure"
  | "review-rework"
  | "compaction"
  | "costly-subagent"
  | "oversized-result"
  | "revert";

export type Incident = {
  kind: IncidentKind;
  line: number;
  excerpt: string;
  toolName?: string;
  count?: number;
  explicit?: boolean;
  commit?: string;
};

export type SessionDigest = {
  sessionId: string;
  transcriptPath: string;
  cwd: string | null;
  gitBranch: string | null;
  startedAt: string | null;
  endedAt: string | null;
  lineCount: number;
  malformedLineCount: number;
  promptCount: number;
  counts: Record<IncidentKind, number>;
  incidents: Incident[];
  prompts: { line: number; excerpt: string }[];
  specPaths: string[];
  editedFiles: string[];
  slowCommands: { line: number; command: string; durationMs: number }[];
};

export type DigestOptions = { includeGit?: boolean };

type JsonObject = Record<string, unknown>;
type ToolUse = { name: string; command: string; script: string; target: string; turnKey: string; foregroundStartedAtMs?: number };
const FILE_EDITING_TOOLS = new Set(["Write", "Edit", "NotebookEdit"]);
const SLOW_COMMAND_MIN_MS = 10_000;
const MAX_SLOW_COMMANDS = 10;
const LOOKUP_COMMAND = /^(which|command -v|type|grep)\b/;

function isLookupMiss(tool: ToolUse | undefined, resultText: string): boolean {
  if (tool?.name !== "Bash" || !/^Exit code 1(\n|$)/.test(resultText)) return false;
  const segmentsAndSeparators = tool.script.trim().split(/(\n|;|&&|\|\||\|)/);
  const separatorBeforeLastCommand = segmentsAndSeparators.at(-2);
  if (separatorBeforeLastCommand === "&&") return false;
  return LOOKUP_COMMAND.test(segmentsAndSeparators.at(-1)?.trim() ?? "");
}
const REVIEW_GATE_SKILLS = new Set(["gating-reviews", "converging-reviews"]);

export function asObject(value: unknown): JsonObject | null {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return null;
  return value as JsonObject;
}

export function asText(value: unknown): string {
  return typeof value === "string" ? value : "";
}

export function contentText(content: unknown): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content.flatMap((block: unknown) => {
    const textBlock = asObject(block);
    return textBlock?.type === "text" ? [asText(textBlock.text)] : [];
  }).join("\n");
}

const MACHINE_TURN_ORIGINS = new Set(["task_notification", "scheduled", "system", "peer"]);

function isMachinePrompt(entry: JsonObject): boolean {
  const originKind = asObject(entry.origin)?.kind;
  if (typeof originKind === "string" && originKind !== "human") return true;
  if (entry.promptSource === "system" || entry.isCompactSummary === true || entry.isVisibleInTranscriptOnly === true) return true;
  return MACHINE_TURN_ORIGINS.has(asText(entry.turnOrigin));
}

const OVERSIZED_OUTPUT_MARKERS = ["<persisted-output>", "Output too large (", "exceeds maximum allowed tokens"];

function isOversizedResult(text: string): boolean {
  return text.length >= 60000 || OVERSIZED_OUTPUT_MARKERS.some((marker) => text.includes(marker));
}

function excerpt(text: string): string {
  return text.replace(/[\s\x00-\x1f\x7f-\x9f]+/g, " ").trim().slice(0, 160);
}

function readObject(line: string): JsonObject | null {
  try {
    return asObject(JSON.parse(line));
  } catch {
    return null;
  }
}

export function isSyntheticPrompt(trimmedText: string, entry: JsonObject): boolean {
  return entry.isMeta === true || isMachinePrompt(entry) || !trimmedText
    || /^(<command-name>|<local-command-stdout>|<command-message>|<system-reminder>|<task-notification>|Caveat:|Base directory for this skill:)/.test(trimmedText);
}

export async function* transcriptEntries(transcriptPath: string): AsyncGenerator<JsonObject | null> {
  const transcriptStream = createReadStream(transcriptPath, { encoding: "utf8" });
  const lines = createInterface({ input: transcriptStream, crlfDelay: Infinity });
  try {
    for await (const line of lines) yield readObject(line);
  } finally {
    lines.close();
    transcriptStream.destroy();
  }
}

function isSessionFile(filePath: string): boolean {
  if (!filePath.endsWith(".jsonl")) return false;
  try {
    return statSync(filePath).isFile();
  } catch {
    return false;
  }
}

function projectDirectories(projectsDir: string): string[] {
  try {
    return readdirSync(projectsDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && entry.name !== "subagents")
      .map((entry) => join(projectsDir, entry.name)).sort();
  } catch {
    return [];
  }
}

export function defaultProjectsDir(): string {
  return join(homedir(), ".claude", "projects");
}

export function findTranscript(sessionIdOrPath: string, projectsDir: string): string | null {
  if (isSessionFile(sessionIdOrPath)) return sessionIdOrPath;
  if (!sessionIdOrPath || /[/\\]/.test(sessionIdOrPath)) return null;
  for (const directory of projectDirectories(projectsDir)) {
    const transcriptPath = join(directory, `${sessionIdOrPath}.jsonl`);
    if (isSessionFile(transcriptPath)) return transcriptPath;
  }
  return null;
}

export function listTranscriptsSince(projectsDir: string, sinceDate: Date | string): string[] {
  const sinceMs = new Date(sinceDate).getTime();
  if (!Number.isFinite(sinceMs)) return [];
  const transcripts: { path: string; modifiedAtMs: number }[] = [];
  for (const directory of projectDirectories(projectsDir)) {
    let filenames: string[];
    try {
      filenames = readdirSync(directory);
    } catch {
      continue;
    }
    for (const filename of filenames) {
      if (!filename.endsWith(".jsonl")) continue;
      const transcriptPath = join(directory, filename);
      try {
        const metadata = statSync(transcriptPath);
        if (!metadata.isFile() || metadata.mtimeMs < sinceMs) continue;
        transcripts.push({ path: transcriptPath, modifiedAtMs: metadata.mtimeMs });
      } catch {
        continue;
      }
    }
  }
  return transcripts.sort((first, second) =>
    first.modifiedAtMs - second.modifiedAtMs || first.path.localeCompare(second.path),
  ).map((transcript) => transcript.path);
}

function appendGitIncidents(digest: SessionDigest): void {
  if (!digest.cwd || !digest.startedAt || !digest.endedAt) return;
  const gitProcess = readGitLog(digest.cwd, digest.startedAt, digest.endedAt);
  if (!gitProcess) return;
  if (gitProcess.status !== 0 || gitProcess.error) return;
  for (const commitLine of gitProcess.stdout.split("\n")) {
    const separator = commitLine.indexOf("\t");
    if (separator < 0 || !/^(Revert |fixup!|squash!)/.test(commitLine.slice(separator + 1))) continue;
    digest.incidents.push({ kind: "revert", line: 0, excerpt: "", commit: commitLine.slice(0, 7) });
    digest.counts.revert += 1;
  }
}

function readGitLog(cwd: string, startedAt: string, endedAt: string): SpawnSyncReturns<string> | null {
  try {
    return spawnSync("git", [
      "-C", cwd, "log", `--since=${startedAt}`, `--until=${endedAt}`, "--format=%H%x09%s",
    ], { encoding: "utf8", timeout: 1000 });
  } catch {
    return null;
  }
}

type DigestRecorder = {
  addIncident: (kind: IncidentKind, text: string) => Incident;
  recordPrompt: (text: string, entry: JsonObject) => void;
  recordQuestionAnswers: (toolUseResult: JsonObject | null, entry: JsonObject) => void;
  recordToolUse: (block: JsonObject, entryTimestampMs: number, turnKey: string) => void;
  recordToolResult: (block: JsonObject, toolUseResult: JsonObject | null, resultTimestampMs: number) => void;
};

const CLAUDE_LINE_TYPES = new Set(["user", "assistant", "system"]);
const CODEX_LINE_TYPES = new Set(["session_meta", "response_item", "event_msg", "turn_context", "compacted"]);
const CODEX_HOOK_BLOCK = /Command blocked by (\w+) hook: ([\s\S]*)/;
const CODEX_FAILED_OUTPUT = /^Script failed|^Process exited with code [1-9]|"exit_code":\s*[1-9]/m;

function recordLineMetadata(entry: JsonObject, digest: SessionDigest): void {
  const sessionMeta = entry.type === "session_meta" ? asObject(entry.payload) : null;
  const sessionId = sessionMeta ? sessionMeta.id : entry.sessionId;
  const cwd = sessionMeta ? sessionMeta.cwd : entry.cwd;
  if (typeof sessionId === "string" && sessionId) digest.sessionId = sessionId;
  if (typeof cwd === "string" && digest.cwd === null) digest.cwd = cwd;
  if (typeof entry.gitBranch === "string" && digest.gitBranch === null) digest.gitBranch = entry.gitBranch;
  if (typeof entry.timestamp === "string" && Number.isFinite(Date.parse(entry.timestamp))) {
    digest.startedAt ??= entry.timestamp;
    digest.endedAt = entry.timestamp;
  }
}

function recordClaudeEntry(entry: JsonObject, lineNumber: number, recorder: DigestRecorder): void {
  const entryTimestampMs = typeof entry.timestamp === "string" ? Date.parse(entry.timestamp) : Number.NaN;
  if (entry.type === "system") {
    if (entry.subtype === "compact_boundary") recorder.addIncident("compaction", asText(entry.subtype));
    return;
  }
  const content = asObject(entry.message)?.content;
  if (entry.type === "user" && typeof content === "string") {
    recorder.recordPrompt(content, entry);
    return;
  }
  if (!Array.isArray(content)) return;
  const blocks = content.map(asObject).filter((block): block is JsonObject => block !== null);
  if (entry.type === "user") {
    const promptText = blocks.filter((block) => block.type === "text").map((block) => asText(block.text)).join("\n");
    recorder.recordPrompt(promptText, entry);
    for (const block of blocks) {
      if (block.type === "tool_result") recorder.recordToolResult(block, asObject(entry.toolUseResult), entryTimestampMs);
    }
    recorder.recordQuestionAnswers(asObject(entry.toolUseResult), entry);
    return;
  }
  for (const block of blocks) {
    if (block.type === "tool_use") recorder.recordToolUse(block, entryTimestampMs, asText(asObject(entry.message)?.id) || `line-${lineNumber}`);
  }
}

async function readTranscriptLines(transcriptPath: string, digest: SessionDigest, recorder: DigestRecorder): Promise<"claude" | "codex"> {
  let hasClaudeLine = false;
  let hasCodexLine = false;
  try {
    for await (const entry of transcriptEntries(transcriptPath)) {
      digest.lineCount += 1;
      if (!entry) {
        digest.malformedLineCount += 1;
        continue;
      }
      if (typeof entry.sessionId === "string") hasClaudeLine = true;
      const isCodexLine = CODEX_LINE_TYPES.has(asText(entry.type));
      if (!isCodexLine && !CLAUDE_LINE_TYPES.has(asText(entry.type))) continue;
      recordLineMetadata(entry, digest);
      if (entry.type === "compacted") recorder.addIncident("compaction", "compacted");
      hasCodexLine ||= isCodexLine;
      hasClaudeLine ||= !isCodexLine;
      if (!isCodexLine) recordClaudeEntry(entry, digest.lineCount, recorder);
    }
  } catch (error) {
    throw new Error(`Cannot read transcript ${transcriptPath}: ${error instanceof Error ? error.message : String(error)}`);
  }
  if (hasCodexLine) return "codex";
  if (!hasClaudeLine && digest.lineCount > digest.malformedLineCount) {
    throw new Error(`Cannot read transcript ${transcriptPath}: no line is a Claude Code or Codex entry`);
  }
  return "claude";
}

function codexResultBlock(toolUseId: string, text: string): JsonObject {
  const hookBlock = CODEX_HOOK_BLOCK.exec(text);
  const content = hookBlock ? `${hookBlock[1]} hook error: ${hookBlock[2]}` : text;
  return { tool_use_id: toolUseId, content, is_error: Boolean(hookBlock) || CODEX_FAILED_OUTPUT.test(text) };
}

async function readCodexEvents(transcriptPath: string, digest: SessionDigest, recorder: DigestRecorder): Promise<void> {
  const totalLineCount = digest.lineCount;
  const { codexRolloutEvents } = await import("./codex-rollout.mjs");
  let turnCount = 0;
  for await (const event of codexRolloutEvents(transcriptPath)) {
    digest.lineCount = event.line;
    if (event.kind === "prompt") {
      turnCount += 1;
      recorder.recordPrompt(event.text, {});
    }
    if (event.kind === "toolUse") recorder.recordToolUse({ id: event.id, name: event.name, input: event.input }, Number.NaN, `turn-${turnCount}`);
    if (event.kind === "toolResult") recorder.recordToolResult(codexResultBlock(event.toolUseId, event.text), null, Number.NaN);
  }
  digest.lineCount = totalLineCount;
}

export async function digestTranscript(
  transcriptPath: string,
  options: DigestOptions = {},
): Promise<SessionDigest> {
  const digest: SessionDigest = {
    sessionId: basename(transcriptPath, ".jsonl"), transcriptPath,
    cwd: null, gitBranch: null, startedAt: null, endedAt: null,
    lineCount: 0, malformedLineCount: 0, promptCount: 0,
    counts: {
      correction: 0, interrupt: 0, "permission-denial": 0, "hook-denial": 0,
      "tool-error": 0, "repeated-failure": 0, "review-rework": 0, compaction: 0,
      "costly-subagent": 0, "oversized-result": 0, revert: 0,
    },
    incidents: [],
    prompts: [],
    specPaths: [],
    editedFiles: [],
    slowCommands: [],
  };
  const toolsById = new Map<string, ToolUse>();
  const toolUseCountByTurn = new Map<string, number>();
  const failuresByCommand = new Map<string, { count: number; incident?: Incident }>();
  const pendingDenialByToolTarget = new Map<string, Incident>();
  const droppedIncidents = new Set<Incident>();
  let hasGateRunSinceLanding = false;
  let hasPendingInterrupt = false;

  function addIncident(kind: IncidentKind, text: string, fields: Partial<Incident> = {}): Incident {
    const incident = { kind, line: digest.lineCount, excerpt: excerpt(text), ...fields };
    digest.incidents.push(incident);
    digest.counts[kind] += 1;
    return incident;
  }

  function recordPrompt(text: string, entry: JsonObject): void {
    const trimmed = text.trim();
    if (trimmed.startsWith("[Request interrupted by user")) {
      addIncident("interrupt", text);
      hasPendingInterrupt = true;
      return;
    }
    if (isSyntheticPrompt(trimmed, entry)) return;
    const ownWords = trimmed.replace(/<pasted_content\b[\s\S]*?<\/pasted_content>/g, " ").trim();
    const isRedirect = /^(no|nope|stop|wait|wrong|actually|instead|undo|revert)\b|don't|do not|not what i|why did you|that's wrong|you should have|i said|i told you|\bupstream\b|root cause|in the first place|used to work/.test(ownWords.toLowerCase());
    if (hasPendingInterrupt || (digest.promptCount > 0 && isRedirect)) {
      addIncident("correction", text, { explicit: true });
    }
    if (digest.promptCount > 0) digest.prompts.push({ line: digest.lineCount, excerpt: excerpt(ownWords) });
    digest.promptCount += 1;
    hasPendingInterrupt = false;
  }

  function recordQuestionAnswers(toolUseResult: JsonObject | null, entry: JsonObject): void {
    if (!Array.isArray(toolUseResult?.questions)) return;
    const answersByQuestion = asObject(toolUseResult.answers);
    if (!answersByQuestion) return;
    const optionLabels = new Set(toolUseResult.questions.flatMap((question: unknown) => {
      const options = asObject(question)?.options;
      return Array.isArray(options) ? options.map((option: unknown) => asText(asObject(option)?.label)) : [];
    }));
    const annotationsByQuestion = asObject(toolUseResult.annotations);
    for (const [question, answer] of Object.entries(answersByQuestion)) {
      const typedAnswer = typeof answer === "string" && answer !== "(notes only)" && !isOptionPick(answer, optionLabels) ? answer : "";
      const notes = asText(asObject(annotationsByQuestion?.[question])?.notes);
      const ownWords = [typedAnswer, notes].filter(Boolean).join(" ");
      if (ownWords) recordPrompt(ownWords, entry);
    }
  }

  function isOptionPick(answer: string, optionLabels: Set<string>): boolean {
    if (optionLabels.has(answer)) return true;
    return [...optionLabels].some((label) => label !== "" && answer.startsWith(`${label}, `) && isOptionPick(answer.slice(label.length + 2), optionLabels));
  }

  function recordSpecPath(filePath: string): void {
    const expandedPath = filePath.startsWith("~/") ? join(homedir(), filePath.slice(2)) : filePath;
    if (!isAbsolute(expandedPath) || !expandedPath.endsWith(".json") || expandedPath.endsWith(".intent.json")) return;
    const specPath = resolve(expandedPath);
    const specStoreDirectories = [specsDirectory(), specArchiveDirectory(), join(homedir(), ".claude", "specs"), join(homedir(), ".claude", "spec-archive")];
    if (!specStoreDirectories.some((directory) => specPath.startsWith(`${directory}/`))) return;
    if (!digest.specPaths.includes(specPath)) digest.specPaths.push(specPath);
  }

  function recordToolUse(block: JsonObject, entryTimestampMs: number, turnKey: string): void {
    const name = asText(block.name);
    const input = asObject(block.input);
    const command = asText(input?.command).replace(/\s+/g, " ").trim();
    if (name === "Write" || name === "Edit") recordSpecPath(asText(input?.file_path));
    if (name === "Bash") {
      for (const invocation of asText(input?.command).matchAll(/\bspecifying\/(?:archive|cut|validate)\.ts["']?\s+(?:"([^"\n]+\.json)"|'([^'\n]+\.json)'|([^\s;|&<>"']+\.json)(?=$|[\s;|&<>]))/g)) {
        recordSpecPath(invocation[1] ?? invocation[2] ?? invocation[3] ?? "");
      }
    }
    const target = asText(input?.file_path) || asText(input?.notebook_path) || command;
    const isForegroundBash = name === "Bash" && input?.run_in_background !== true && Number.isFinite(entryTimestampMs);
    const foregroundStartedAtMs = isForegroundBash ? entryTimestampMs : undefined;
    toolUseCountByTurn.set(turnKey, (toolUseCountByTurn.get(turnKey) ?? 0) + 1);
    if (typeof block.id === "string") toolsById.set(block.id, { name, command, script: asText(input?.command), target, turnKey, foregroundStartedAtMs });
    if (name !== "Skill" || !REVIEW_GATE_SKILLS.has(asText(input?.skill))) return;
    if (hasGateRunSinceLanding) addIncident("review-rework", asText(input?.skill), { toolName: name });
    hasGateRunSinceLanding = true;
  }

  function dropRecoveredDenial(denial: Incident, tool: ToolUse | undefined): void {
    droppedIncidents.add(denial);
    digest.counts["hook-denial"] -= 1;
    const failures = tool?.name === "Bash" ? failuresByCommand.get(tool.command) : undefined;
    if (!failures) return;
    failures.count -= 1;
    if (!failures.incident) return;
    failures.incident.count = failures.count;
    if (failures.count >= 2) return;
    droppedIncidents.add(failures.incident);
    digest.counts["repeated-failure"] -= 1;
    failures.incident = undefined;
  }

  function recordCommandDuration(tool: ToolUse | undefined, resultTimestampMs: number): void {
    if (tool?.foregroundStartedAtMs === undefined || !Number.isFinite(resultTimestampMs)) return;
    if (toolUseCountByTurn.get(tool.turnKey) !== 1) return;
    const durationMs = resultTimestampMs - tool.foregroundStartedAtMs;
    if (durationMs < SLOW_COMMAND_MIN_MS) return;
    digest.slowCommands.push({ line: digest.lineCount, command: excerpt(tool.command), durationMs });
  }

  function recordToolResult(block: JsonObject, toolUseResult: JsonObject | null, resultTimestampMs: number): void {
    const text = contentText(block.content);
    const tool = toolsById.get(asText(block.tool_use_id));
    const toolFields = tool?.name ? { toolName: tool.name } : {};
    if (isOversizedResult(text)) addIncident("oversized-result", text, toolFields);
    if (tool?.name === "Bash" && /\bland\.ts\b/.test(tool.command) && /"outcome":"COMMITTED"/.test(text)) hasGateRunSinceLanding = false;
    if ((tool?.name === "Agent" || tool?.name === "Task" || typeof toolUseResult?.agentType === "string") && typeof toolUseResult?.totalTokens === "number" && toolUseResult.totalTokens >= 150000) {
      addIncident("costly-subagent", text, { ...toolFields, count: toolUseResult.totalTokens });
    }
    const toolTargetKey = tool?.target ? `${tool.name}\u0000${tool.target}` : "";
    const pendingDenial = pendingDenialByToolTarget.get(toolTargetKey);
    pendingDenialByToolTarget.delete(toolTargetKey);
    if (pendingDenial && block.is_error !== true) dropRecoveredDenial(pendingDenial, tool);
    if (block.is_error !== true && tool && FILE_EDITING_TOOLS.has(tool.name) && !digest.editedFiles.includes(tool.target)) digest.editedFiles.push(tool.target);
    if (block.is_error !== true) {
      recordCommandDuration(tool, resultTimestampMs);
      return;
    }
    const trimmed = text.trim();
    if (isLookupMiss(tool, trimmed)) return;
    const hookLabel = trimmed.match(/^([^\s<>]+) hook error/)?.[1];
    const isPermissionDenial = /^(Permission to use .* has been denied|The user doesn't want to proceed|This command requires approval|Claude requested permissions to|Permission for this command was denied)/.test(trimmed);
    const kind = isPermissionDenial ? "permission-denial" : hookLabel ? "hook-denial" : "tool-error";
    if (kind === "tool-error") recordCommandDuration(tool, resultTimestampMs);
    const incident = addIncident(kind, text, hookLabel ? { toolName: hookLabel } : toolFields);
    if (kind === "hook-denial" && toolTargetKey) pendingDenialByToolTarget.set(toolTargetKey, incident);
    if (tool?.name !== "Bash" || !tool.command) return;
    const failures = failuresByCommand.get(tool.command) ?? { count: 0 };
    failures.count += 1;
    failuresByCommand.set(tool.command, failures);
    if (failures.count === 2) {
      failures.incident = addIncident("repeated-failure", tool.command, { toolName: "Bash", count: 2 });
    }
    if (failures.incident) failures.incident.count = failures.count;
  }

  const recorder = { addIncident, recordPrompt, recordQuestionAnswers, recordToolUse, recordToolResult };
  const format = await readTranscriptLines(transcriptPath, digest, recorder);
  if (format === "codex") await readCodexEvents(transcriptPath, digest, recorder);
  digest.incidents = digest.incidents.filter((incident) => !droppedIncidents.has(incident)).sort((first, second) => first.line - second.line);
  digest.slowCommands = digest.slowCommands.sort((first, second) => second.durationMs - first.durationMs).slice(0, MAX_SLOW_COMMANDS);
  if (options.includeGit !== false) appendGitIncidents(digest);
  return digest;
}
