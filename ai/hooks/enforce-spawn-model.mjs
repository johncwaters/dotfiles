#!/usr/bin/env node
import { allow, denyPreToolUse, readPayload, SPAWN_TOOLS } from "./hook-io.mjs";
import { childTemplateHandOffDenial } from "./skill-run.mjs";

const GLIMMERVOID_SESSION_TOOL = /^mcp__glimmervoid(?:_glimmervoid)?__session$/;

const REQUIRED_PROMPT_MARKERS = [
  { label: "Scope:", pattern: /^\s*(?:#{1,6}\s*)?scope:/im },
  { label: "Out of scope:", pattern: /^\s*(?:#{1,6}\s*)?out of scope:/im },
  {
    label: "Definition of done:",
    pattern: /^\s*(?:#{1,6}\s*)?definition of done:/im,
  },
];

const UNSCOPED_SUBAGENT_TYPES = new Set(["fork", "web-fetch"]);

const MAX_SCOPE_LINE_LENGTH = 200;

function scopeSkeleton(prompt, missingMarkers) {
  const firstLine = prompt.split("\n").map((line) => line.trim()).find(Boolean) ?? "";
  const scopeLine = firstLine.slice(0, MAX_SCOPE_LINE_LENGTH);
  return missingMarkers.map((label) => (label === "Scope:" && scopeLine ? `Scope: ${scopeLine}` : `${label} <fill in>`)).join("\n");
}

const PIN_HINT =
  'Re-issue the call with an explicit model: "opus" (default coding tier), ' +
  '"fable" (top tier, for the highest-stakes judgment), "sonnet" (one-shot ' +
  'mechanical slices), or "haiku" (one-shot basics whose whole output is a ' +
  'short checkable answer).';

function childPromptOf(input) {
  const refs = Array.isArray(input.refs) ? input.refs : [];
  if (input.action === "spawn") return [input.prompt, ...(Array.isArray(input.done) ? input.done : []), ...refs].filter((part) => typeof part === "string").join("\n");
  if (input.action === "send") return [input.text, ...refs].filter((part) => typeof part === "string").join("\n");
  return "";
}

async function guardSkillHandOff(payload) {
  const input = payload.tool_input;
  if (!input || typeof input !== "object" || typeof payload.transcript_path !== "string") allow();
  const denial = await childTemplateHandOffDenial(childPromptOf(input), payload.transcript_path);
  if (denial) denyPreToolUse(denial);
  allow();
}

async function main() {
  const payload = readPayload();
  if (!payload || typeof payload !== "object") allow();
  if (GLIMMERVOID_SESSION_TOOL.test(String(payload.tool_name || ""))) await guardSkillHandOff(payload);
  if (!SPAWN_TOOLS.has(payload.tool_name)) allow();

  const input = payload.tool_input;
  if (!input || typeof input !== "object") allow();

  if (UNSCOPED_SUBAGENT_TYPES.has(input.subagent_type)) allow();
  if (typeof input.prompt !== "string") allow();

  const prompt = input.prompt;
  const missingMarkers = REQUIRED_PROMPT_MARKERS.filter(
    ({ pattern }) => !pattern.test(prompt)
  ).map(({ label }) => label);
  const denialReasons = [];
  if (missingMarkers.length > 0)
    denialReasons.push(
      `Subagent spawn prompt is missing required scope markers: ${missingMarkers.join(", ")}\n` +
        `Add these lines to the prompt, filling each <fill in>:\n${scopeSkeleton(prompt, missingMarkers)}`
    );

  const model =
    typeof input.model === "string" ? input.model.trim().toLowerCase() : "";
  if (model === "" && payload.agent === "claude")
    denialReasons.push(
      "Subagent spawn without an explicit model pin: omitting `model` " +
        "inherits the session model, so the tier becomes an accident " +
        "rather than a choice. " +
        PIN_HINT
    );

  if (denialReasons.length > 0) denyPreToolUse(denialReasons.join("\n\n"));
  allow();
}

try {
  await main();
} catch {
  allow();
}
