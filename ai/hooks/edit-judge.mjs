import fs from "node:fs";
import path from "node:path";
import { replayEdits } from "./edit-replay.mjs";
import { fileChangesOf } from "./agent-payload.mjs";
import { growthBetween, growthReasonLines, GROWTH_RULES, judgeFor } from "./growth-rules.mjs";
import { allow, denyPreToolUse, readPayload } from "./hook-io.mjs";
import { fileFormatDenials } from "./validate-file.mjs";

const MEMORY_FOLDER_RE = /[\\/]memory[\\/][^\\/]+\.md$/;

function readBaseline(filePath) {
  try {
    return fs.readFileSync(filePath, "utf8");
  } catch (readError) {
    if (readError?.code === "ENOENT") return "";
    return null;
  }
}

function judgeWrite(toolInput, judge) {
  const before = readBaseline(toolInput.baseline_path ?? toolInput.file_path);
  if (before === null) return null;
  const content = typeof toolInput.content === "string" ? toolInput.content : "";
  return growthBetween(judge, before, content);
}

function editsOf(toolInput) {
  const edits = Array.isArray(toolInput.edits) ? toolInput.edits : [toolInput];
  return edits.filter((edit) => edit && typeof edit === "object");
}

function judgeFragments(edits, judge) {
  let added = 0;
  const samples = [];
  for (const edit of edits) {
    const oldString = typeof edit.old_string === "string" ? edit.old_string : "";
    const newString = typeof edit.new_string === "string" ? edit.new_string : "";
    const fragment = growthBetween(judge, oldString, newString);
    added += fragment.added;
    samples.push(...fragment.samples);
  }
  return { added, samples };
}

function judgeEdits(toolInput, judge) {
  const edits = editsOf(toolInput);
  const baseline = readBaseline(toolInput.file_path);
  if (baseline === null) return null;
  if (baseline === "" || edits.some((edit) => typeof edit.old_string !== "string" || edit.old_string === "")) {
    return judgeFragments(edits, judge);
  }
  const replay = replayEdits({ edits }, toolInput.file_path, { shouldFlagUnmatchedReplaceAll: false });
  if (replay.hasUnmatchedOldString) return judgeFragments(edits, judge);
  return growthBetween(judge, baseline, replay.content);
}

function hasValidEditStrings(edit) {
  return edit && typeof edit === "object" &&
    typeof edit.old_string === "string" && typeof edit.new_string === "string";
}

function isJudgeableChange(change) {
  const toolInput = change.tool_input;
  if (!toolInput || typeof toolInput !== "object" || typeof toolInput.file_path !== "string") return false;
  if (change.tool_name === "Write") return typeof toolInput.content === "string";
  if (change.tool_name === "Edit") return hasValidEditStrings(toolInput);
  return Array.isArray(toolInput.edits) && toolInput.edits.every(hasValidEditStrings);
}

function judgeChange(change, judge) {
  const toolInput = change.tool_input;
  if (change.tool_name === "Write") return judgeWrite(toolInput, judge);
  return judgeEdits(toolInput, judge) ?? judgeFragments(editsOf(toolInput), judge);
}

function ruleDenial(rule, changes) {
  let addedCount = 0;
  let firstGrowingPath = "";
  const samples = [];
  for (const change of changes) {
    if (!isJudgeableChange(change)) continue;
    const filePath = change.tool_input.file_path;
    const judge = judgeFor(rule, filePath);
    if (!judge) continue;
    const judgement = judgeChange(change, judge);
    if (!judgement || judgement.added <= 0) continue;
    addedCount += judgement.added;
    firstGrowingPath ||= filePath;
    samples.push(...judgement.samples);
  }
  if (addedCount === 0) return [];
  return [[`${rule.title} blocked this write to ${path.basename(firstGrowingPath)}.`, ...growthReasonLines(rule, addedCount, samples)].join("\n")];
}

function ruleDenialOrNone(rule, changes) {
  try {
    return ruleDenial(rule, changes);
  } catch {
    return [];
  }
}

function denyAny(denials) {
  if (denials.length > 0) denyPreToolUse(denials.join("\n\n"));
}

async function specGraphJudgement(changes) {
  try {
    const { graphValidatorLoadFailed, specGraphDenials } = await import("./validate-spec.mjs");
    const denials = await specGraphDenials(changes);
    return { denials, hasLoadFailed: graphValidatorLoadFailed() };
  } catch (loadError) {
    process.stderr.write(`${loadError?.stack ?? loadError}\n`);
    return { denials: [], hasLoadFailed: true };
  }
}

async function memoryDenials(payload, changes) {
  const isSharedMemoryCall = payload.tool_name === "mcp__glimmervoid__memory";
  if (!isSharedMemoryCall && !changes.some((change) => MEMORY_FOLDER_RE.test(change.tool_input?.file_path ?? ""))) return [];
  const { changedNotesOf, memoryNoteDenials } = await import("./memory-judge.mjs");
  return memoryNoteDenials(changedNotesOf(payload, changes), process.env.CLAUDE_PROJECT_DIR ?? payload.cwd);
}

function denialsOrNone(judge) {
  try {
    return judge();
  } catch {
    return [];
  }
}

try {
  const payload = readPayload();
  if (!payload || typeof payload !== "object") allow();
  const changes = fileChangesOf(payload);
  denyAny(GROWTH_RULES.flatMap((rule) => ruleDenialOrNone(rule, changes)));
  const specJudgement = await specGraphJudgement(changes);
  denyAny([...denialsOrNone(() => fileFormatDenials(changes)), ...specJudgement.denials]);
  denyAny(await memoryDenials(payload, changes));
  if (specJudgement.hasLoadFailed) process.exit(1);
  allow();
} catch {
  allow();
}
