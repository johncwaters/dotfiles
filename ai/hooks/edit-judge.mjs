import fs from "node:fs";
import path from "node:path";
import { replayEdits } from "./edit-replay.mjs";
import { commentLinesOnlyInAfter } from "./comment-scanner.mjs";
import { fileChangesOf } from "./agent-payload.mjs";
import { growthReasonLines, GROWTH_RULES, isRuleInScope } from "./growth-rules.mjs";
import { allow, denyPreToolUse, readPayload } from "./hook-io.mjs";
import { fileFormatDenials } from "./validate-file.mjs";

function readBaseline(filePath) {
  try {
    return fs.readFileSync(filePath, "utf8");
  } catch (readError) {
    if (readError?.code === "ENOENT") return "";
    return null;
  }
}

function compareDocuments(before, after, syntax, scanLines) {
  const beforeLines = scanLines(before, syntax);
  const afterLines = scanLines(after, syntax);
  return {
    added: afterLines.length - beforeLines.length,
    samples: commentLinesOnlyInAfter(beforeLines, afterLines),
  };
}

function judgeWrite(toolInput, syntax, scanLines) {
  const before = readBaseline(toolInput.baseline_path ?? toolInput.file_path);
  if (before === null) return null;
  const content = typeof toolInput.content === "string" ? toolInput.content : "";
  return compareDocuments(before, content, syntax, scanLines);
}

function editsOf(toolInput) {
  const edits = Array.isArray(toolInput.edits) ? toolInput.edits : [toolInput];
  return edits.filter((edit) => edit && typeof edit === "object");
}

function judgeFragments(edits, syntax, scanLines) {
  let added = 0;
  const samples = [];
  for (const edit of edits) {
    const oldString = typeof edit.old_string === "string" ? edit.old_string : "";
    const newString = typeof edit.new_string === "string" ? edit.new_string : "";
    const fragment = compareDocuments(oldString, newString, syntax, scanLines);
    added += fragment.added;
    samples.push(...fragment.samples);
  }
  return { added, samples };
}

function samplesSuppliedByCall(toolInput, samples) {
  const supplied = [
    typeof toolInput.content === "string" ? toolInput.content : "",
    ...editsOf(toolInput).map((edit) =>
      typeof edit.new_string === "string" ? edit.new_string : "",
    ),
  ].join("\n");
  return samples.filter((line) => supplied.includes(line));
}

function judgeEdits(toolInput, syntax, scanLines) {
  const edits = editsOf(toolInput);
  const baseline = readBaseline(toolInput.file_path);
  if (baseline === null) return null;
  if (baseline === "" || edits.some((edit) => typeof edit.old_string !== "string" || edit.old_string === "")) {
    return judgeFragments(edits, syntax, scanLines);
  }
  const replay = replayEdits({ edits }, toolInput.file_path, { shouldFlagUnmatchedReplaceAll: false });
  if (replay.hasUnmatchedOldString) return judgeFragments(edits, syntax, scanLines);
  return compareDocuments(baseline, replay.content, syntax, scanLines);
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

function judgeChange(change, syntax, scanLines) {
  const toolInput = change.tool_input;
  if (change.tool_name === "Write") return judgeWrite(toolInput, syntax, scanLines);
  return judgeEdits(toolInput, syntax, scanLines) ?? judgeFragments(editsOf(toolInput), syntax, scanLines);
}

function ruleDenial(rule, changes) {
  let addedCount = 0;
  let firstGrowingPath = "";
  const samples = [];
  for (const change of changes) {
    if (!isJudgeableChange(change)) continue;
    const filePath = change.tool_input.file_path;
    const syntax = rule.syntaxFor(filePath);
    if (!syntax) continue;
    const judgement = judgeChange(change, syntax, rule.scanLines);
    if (!judgement || judgement.added <= 0 || !isRuleInScope(rule, filePath)) continue;
    addedCount += judgement.added;
    firstGrowingPath ||= filePath;
    samples.push(...(rule.hasMeasuredSamples ? judgement.samples : samplesSuppliedByCall(change.tool_input, judgement.samples)));
  }
  if (addedCount === 0 || (rule.needsSample && samples.length === 0)) return [];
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
  denyAny(GROWTH_RULES.filter((rule) => !rule.isOwnedOnly).flatMap((rule) => ruleDenialOrNone(rule, changes)));
  for (const ownedOnlyRule of GROWTH_RULES.filter((rule) => rule.isOwnedOnly)) denyAny(ruleDenialOrNone(ownedOnlyRule, changes));
  const specJudgement = await specGraphJudgement(changes);
  denyAny([...denialsOrNone(() => fileFormatDenials(changes)), ...specJudgement.denials]);
  if (specJudgement.hasLoadFailed) process.exit(1);
  allow();
} catch {
  allow();
}
