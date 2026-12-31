import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import { readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { basename, isAbsolute, join, resolve } from "node:path";
import { specArchiveDirectory, specsDirectory } from "../../specifying/lib/spec-store.ts";
import { agySessionIdFromPath, agyStepEvents, applyAgyDigestMetadata, createAgyStreamState, defaultAgyBrainDir, findAgyTranscript, isAgyCompaction, isAgyEntry, listAgyTranscriptsSince } from "./agy-transcript.mjs";
import { codexStepEvents, createCodexStreamState, defaultCodexSessionsDir, findCodexTranscript, listCodexTranscriptsSince } from "./codex-rollout.mjs";
import { createPiStreamState, defaultPiSessionsDir, findPiTranscript, isPiCompaction, isPiSessionHeader, listPiTranscriptsSince, piEntryEvents } from "./pi-transcript.mjs";
import { asObject, asText, transcriptEntries, type JsonObject } from "./transcript-lines.ts";

export { asObject, asText, defaultAgyBrainDir, defaultCodexSessionsDir, defaultPiSessionsDir, transcriptEntries };

export type IncidentKind =
  | "correction" | "interrupt" | "permission-denial" | "hook-denial" | "tool-error"
  | "repeated-failure" | "review-rework" | "compaction" | "costly-subagent" | "oversized-result" | "revert";

export type Incident = { kind: IncidentKind; line: number; excerpt: string; toolName?: string; count?: number; explicit?: boolean; commit?: string };

export type SessionDigest = {
  sessionId: string; transcriptPath: string; cwd: string | null; gitBranch: string | null;
  startedAt: string | null; endedAt: string | null; lineCount: number; malformedLineCount: number; promptCount: number;
  counts: Record<IncidentKind, number>; incidents: Incident[];
  prompts: { line: number; excerpt: string }[]; specPaths: string[]; editedFiles: string[];
  slowCommands: { line: number; command: string; durationMs: number }[];
};

export type DigestOptions = { includeGit?: boolean };

type ToolUse = { name: string; command: string; script: string; target: string; turnKey: string; foregroundStartedAtMs?: number };
const FILE_EDITING_TOOLS = new Set(["Write", "Edit", "MultiEdit", "NotebookEdit"]);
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

const OVERSIZED_OUTPUT_MARKERS = [
  "<persisted-output>",
  "Output too large (",
  "exceeds maximum allowed tokens",
  "The tool's output was truncated due to being too long.",
];

function isOversizedResult(text: string): boolean {
  return text.length >= 60000 || OVERSIZED_OUTPUT_MARKERS.some((marker) => text.includes(marker));
}

function excerpt(text: string): string {
  return text.replace(/[\s\x00-\x1f\x7f-\x9f]+/g, " ").trim().slice(0, 160);
}

export function isSyntheticPrompt(trimmedText: string, entry: JsonObject): boolean {
  return entry.isMeta === true || isMachinePrompt(entry) || !trimmedText
    || /^(<command-name>|<local-command-stdout>|<command-message>|<system-reminder>|<task-notification>|Caveat:|Base directory for this skill:)/.test(trimmedText);
}

function fileModifiedAtMs(filePath: string): number | null {
  try {
    const metadata = statSync(filePath);
    return metadata.isFile() ? metadata.mtimeMs : null;
  } catch { return null; }
}

function directoryFiles(directory: string): string[] {
  try { return readdirSync(directory); } catch { return []; }
}

function isSessionFile(filePath: string): boolean {
  return filePath.endsWith(".jsonl") && fileModifiedAtMs(filePath) !== null;
}

function projectDirectories(projectsDir: string): string[] {
  if (!projectsDir) return [];
  try {
    return readdirSync(projectsDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && entry.name !== "subagents")
      .map((entry) => join(projectsDir, entry.name)).sort();
  } catch { return []; }
}

export function defaultProjectsDir(): string {
  return join(homedir(), ".claude", "projects");
}

export function findTranscript(sessionIdOrPath: string, projectsDir: string, agyDir = "", codexDir = "", piDir = ""): string | null {
  if (isSessionFile(sessionIdOrPath)) return sessionIdOrPath;
  if (!sessionIdOrPath || /[/\\]/.test(sessionIdOrPath)) return null;
  for (const directory of projectDirectories(projectsDir)) {
    const transcriptPath = join(directory, `${sessionIdOrPath}.jsonl`);
    if (isSessionFile(transcriptPath)) return transcriptPath;
  }
  const agyTranscript = agyDir ? findAgyTranscript(sessionIdOrPath, agyDir) : null;
  if (agyTranscript) return agyTranscript;
  const codexTranscript = codexDir ? findCodexTranscript(sessionIdOrPath, codexDir) : null;
  return codexTranscript ?? (piDir ? findPiTranscript(sessionIdOrPath, piDir) : null);
}

export function listTranscriptsSince(projectsDir: string, sinceDate: Date | string, agyDir = "", codexDir = "", piDir = ""): string[] {
  const sinceMs = new Date(sinceDate).getTime();
  if (!Number.isFinite(sinceMs)) return [];
  const transcripts: { path: string; modifiedAtMs: number }[] = [];
  for (const directory of projectDirectories(projectsDir)) {
    for (const filename of directoryFiles(directory)) {
      if (!filename.endsWith(".jsonl")) continue;
      const transcriptPath = join(directory, filename);
      const modifiedAtMs = fileModifiedAtMs(transcriptPath);
      if (modifiedAtMs !== null && modifiedAtMs >= sinceMs) transcripts.push({ path: transcriptPath, modifiedAtMs });
    }
  }
  if (agyDir) transcripts.push(...listAgyTranscriptsSince(agyDir, sinceMs));
  if (codexDir) transcripts.push(...listCodexTranscriptsSince(codexDir, sinceMs));
  if (piDir) transcripts.push(...listPiTranscriptsSince(piDir, sinceMs));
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
    return spawnSync("git", ["-C", cwd, "log", `--since=${startedAt}`, `--until=${endedAt}`, "--format=%H%x09%s"], { encoding: "utf8", timeout: 1000 });
  } catch { return null; }
}

type DigestRecorder = {
  addIncident: (kind: IncidentKind, text: string) => Incident;
  recordPrompt: (text: string, entry: JsonObject) => void;
  recordQuestionAnswers: (toolUseResult: JsonObject | null, entry: JsonObject) => void;
  recordSkillRun: (skillName: string, toolName?: string) => void;
  recordToolUse: (block: JsonObject, entryTimestampMs: number, turnKey: string) => void;
  recordToolResult: (block: JsonObject, toolUseResult: JsonObject | null, resultTimestampMs: number) => void;
};

const CLAUDE_LINE_TYPES = new Set(["user", "assistant", "system"]);
const CODEX_LINE_TYPES = new Set(["session_meta", "response_item", "event_msg", "turn_context", "compacted"]);
const CODEX_HOOK_BLOCK = /Command blocked by (\w+) hook: ([\s\S]*)/;
const CODEX_FAILED_OUTPUT = /^Script failed|^Process exited with code [1-9]|"exit_code":\s*[1-9]/m;

function gitBranchOf(entry: JsonObject, sessionMeta: JsonObject | null): string {
  return asText(asObject(sessionMeta?.git)?.branch) || asText(entry.gitBranch);
}

function recordLineMetadata(entry: JsonObject, digest: SessionDigest): void {
  const sessionMeta = entry.type === "session_meta" ? asObject(entry.payload) : null;
  const sessionId = sessionMeta ? sessionMeta.id : entry.sessionId;
  const cwd = sessionMeta ? sessionMeta.cwd : entry.cwd;
  const gitBranch = gitBranchOf(entry, sessionMeta);
  if (typeof sessionId === "string" && sessionId) digest.sessionId = sessionId;
  if (typeof cwd === "string" && digest.cwd === null) digest.cwd = cwd;
  if (gitBranch && digest.gitBranch === null) digest.gitBranch = gitBranch;
  const entryTimestamp = asText(entry.timestamp) || asText(entry.created_at);
  if (entryTimestamp && Number.isFinite(Date.parse(entryTimestamp))) {
    digest.startedAt ??= entryTimestamp;
    digest.endedAt = entryTimestamp;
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

type TranscriptFormat = "claude" | "codex" | "agy" | "pi";
type StreamEvent = { kind: string; line: number; timestamp?: string; text?: string; id?: string; name?: string; input?: JsonObject; toolUseId?: string; isError?: boolean };
type ReadState = {
  format: TranscriptFormat | null;
  agyStream: ReturnType<typeof createAgyStreamState>;
  codexStream: ReturnType<typeof createCodexStreamState>;
  piStream: ReturnType<typeof createPiStreamState>;
  streamTurn: { count: number };
};

function codexResultBlock(toolUseId: string, text: string): JsonObject {
  const hookBlock = CODEX_HOOK_BLOCK.exec(text);
  const content = hookBlock ? `${hookBlock[1]} hook error: ${hookBlock[2]}` : text;
  return { tool_use_id: toolUseId, content, is_error: Boolean(hookBlock) || CODEX_FAILED_OUTPUT.test(text) };
}

function recordStreamEvent(event: StreamEvent, recorder: DigestRecorder, turnState: { count: number }, format: TranscriptFormat): void {
  const eventTimestampMs = event.timestamp ? Date.parse(event.timestamp) : Number.NaN;
  const turnKey = format === "agy" ? `turn-${turnState.count}` : `line-${event.line}`;
  if (event.kind === "prompt") { turnState.count += 1; recorder.recordPrompt(asText(event.text), {}); }
  if (event.kind === "skillRun") recorder.recordSkillRun(asText(event.name));
  if (event.kind === "toolUse") recorder.recordToolUse({ id: event.id, name: event.name, input: event.input }, eventTimestampMs, turnKey);
  if (event.kind !== "toolResult") return;
  const resultBlock = format === "codex"
    ? codexResultBlock(asText(event.toolUseId), asText(event.text))
    : { tool_use_id: event.toolUseId, content: event.text, is_error: event.isError === true };
  recorder.recordToolResult(resultBlock, null, eventTimestampMs);
}

function detectEntryFormat(entry: JsonObject): TranscriptFormat | null {
  if (isAgyEntry(entry)) return "agy";
  if (isPiSessionHeader(entry)) return "pi";
  const entryType = asText(entry.type);
  if (CODEX_LINE_TYPES.has(entryType)) return "codex";
  if (typeof entry.sessionId === "string" || CLAUDE_LINE_TYPES.has(entryType)) return "claude";
  return null;
}

function recordPiEntry(entry: JsonObject, digest: SessionDigest, recorder: DigestRecorder, readState: ReadState): void {
  recordLineMetadata(entry, digest);
  if (isPiSessionHeader(entry)) digest.sessionId = asText(entry.id);
  if (isPiCompaction(entry)) recorder.addIncident("compaction", "compacted");
  for (const event of piEntryEvents(entry, digest.lineCount, readState.piStream)) recordStreamEvent(event, recorder, readState.streamTurn, "pi");
}

function processTranscriptEntry(entry: JsonObject, digest: SessionDigest, recorder: DigestRecorder, readState: ReadState): void {
  readState.format ??= detectEntryFormat(entry);
  if (!readState.format) return;
  const entryType = asText(entry.type);
  if (readState.format === "agy") {
    if (typeof entry.step_index !== "number") return;
    recordLineMetadata(entry, digest);
    if (isAgyCompaction(entry)) { recorder.addIncident("compaction", "compacted"); return; }
    for (const event of agyStepEvents(entry, digest.lineCount, readState.agyStream)) recordStreamEvent(event, recorder, readState.streamTurn, "agy");
    return;
  }
  if (readState.format === "codex") {
    if (!CODEX_LINE_TYPES.has(entryType)) return;
    recordLineMetadata(entry, digest);
    if (entryType === "compacted") { recorder.addIncident("compaction", "compacted"); return; }
    for (const event of codexStepEvents(entry, digest.lineCount, readState.codexStream)) {
      recordStreamEvent(event, recorder, readState.streamTurn, "codex");
    }
    return;
  }
  if (readState.format === "pi") return recordPiEntry(entry, digest, recorder, readState);
  if (!CLAUDE_LINE_TYPES.has(entryType)) return;
  recordLineMetadata(entry, digest);
  recordClaudeEntry(entry, digest.lineCount, recorder);
}

async function readTranscriptLines(transcriptPath: string, digest: SessionDigest, recorder: DigestRecorder): Promise<TranscriptFormat> {
  const readState: ReadState = {
    format: null,
    agyStream: createAgyStreamState(),
    codexStream: createCodexStreamState(),
    piStream: createPiStreamState(),
    streamTurn: { count: 0 },
  };
  try {
    for await (const entry of transcriptEntries(transcriptPath)) {
      digest.lineCount += 1;
      if (!entry) { digest.malformedLineCount += 1; continue; }
      processTranscriptEntry(entry, digest, recorder, readState);
    }
  } catch (error) {
    throw new Error(`Cannot read transcript ${transcriptPath}: ${error instanceof Error ? error.message : String(error)}`);
  }
  if (readState.format) return readState.format;
  if (digest.lineCount > digest.malformedLineCount) {
    throw new Error(`Cannot read transcript ${transcriptPath}: no line is a Claude Code, Codex, Antigravity, or pi entry`);
  }
  return "claude";
}

function createEmptyDigest(transcriptPath: string): SessionDigest {
  return {
    sessionId: basename(transcriptPath, ".jsonl"), transcriptPath, cwd: null, gitBranch: null,
    startedAt: null, endedAt: null, lineCount: 0, malformedLineCount: 0, promptCount: 0,
    counts: {
      correction: 0, interrupt: 0, "permission-denial": 0, "hook-denial": 0, "tool-error": 0,
      "repeated-failure": 0, "review-rework": 0, compaction: 0, "costly-subagent": 0, "oversized-result": 0, revert: 0,
    },
    incidents: [], prompts: [], specPaths: [], editedFiles: [], slowCommands: [],
  };
}

function isOptionPick(answer: string, optionLabels: Set<string>): boolean {
  if (optionLabels.has(answer)) return true;
  return [...optionLabels].some((label) => label !== "" && answer.startsWith(`${label}, `) && isOptionPick(answer.slice(label.length + 2), optionLabels));
}

function recordEditedFile(digest: SessionDigest, editedFileSet: Set<string>, tool: ToolUse | undefined, isError: boolean): void {
  if (isError || !tool || !FILE_EDITING_TOOLS.has(tool.name) || !tool.target || editedFileSet.has(tool.target)) return;
  editedFileSet.add(tool.target);
  digest.editedFiles.push(tool.target);
}

export async function digestTranscript(
  transcriptPath: string,
  options: DigestOptions = {},
): Promise<SessionDigest> {
  const digest = createEmptyDigest(transcriptPath);
  const toolsById = new Map<string, ToolUse>();
  const toolUseCountByTurn = new Map<string, number>();
  const failuresByCommand = new Map<string, { count: number; incident?: Incident }>();
  const pendingDenialByToolTarget = new Map<string, Incident>();
  const droppedIncidents = new Set<Incident>();
  const editedFileSet = new Set<string>();
  const specPathSet = new Set<string>();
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

  function recordSpecPath(filePath: string): void {
    const expandedPath = filePath.startsWith("~/") ? join(homedir(), filePath.slice(2)) : filePath;
    if (!isAbsolute(expandedPath) || !expandedPath.endsWith(".json") || expandedPath.endsWith(".intent.json")) return;
    const specPath = resolve(expandedPath);
    const specStoreDirectories = [specsDirectory(), specArchiveDirectory(), join(homedir(), ".claude", "specs"), join(homedir(), ".claude", "spec-archive")];
    if (!specStoreDirectories.some((directory) => specPath.startsWith(`${directory}/`))) return;
    if (specPathSet.has(specPath)) return;
    specPathSet.add(specPath);
    digest.specPaths.push(specPath);
  }

  function recordSkillRun(skillName: string, toolName?: string): void {
    if (!REVIEW_GATE_SKILLS.has(skillName)) return;
    if (hasGateRunSinceLanding) addIncident("review-rework", skillName, toolName ? { toolName } : {});
    hasGateRunSinceLanding = true;
  }

  function recordToolUse(block: JsonObject, entryTimestampMs: number, turnKey: string): void {
    const name = asText(block.name);
    const input = asObject(block.input);
    const command = asText(input?.command).replace(/\s+/g, " ").trim();
    if (FILE_EDITING_TOOLS.has(name)) recordSpecPath(asText(input?.file_path));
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
    if (name === "Skill") recordSkillRun(asText(input?.skill), name);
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
    recordEditedFile(digest, editedFileSet, tool, block.is_error === true);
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

  const recorder = { addIncident, recordPrompt, recordQuestionAnswers, recordSkillRun, recordToolUse, recordToolResult };
  const format = await readTranscriptLines(transcriptPath, digest, recorder);
  if (format === "agy" || agySessionIdFromPath(transcriptPath)) applyAgyDigestMetadata(transcriptPath, digest);
  digest.incidents = digest.incidents.filter((incident) => !droppedIncidents.has(incident)).sort((first, second) => first.line - second.line);
  digest.slowCommands = digest.slowCommands.sort((first, second) => second.durationMs - first.durationMs).slice(0, MAX_SLOW_COMMANDS);
  if (options.includeGit !== false) appendGitIncidents(digest);
  return digest;
}
