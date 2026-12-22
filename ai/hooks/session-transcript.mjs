import { asObject, asText, contentText, isSyntheticPrompt, transcriptEntries } from "../skills/running-retros/lib/digest.ts";
import { declaredAgent, normalizePayload } from "./agent-payload.mjs";
import { codexRolloutEvents, skillNameAt } from "../skills/running-retros/lib/codex-rollout.mjs";

export { isSkillRun } from "./skill-run.mjs";

const SLASH_COMMAND = /<command-name>\/?([^<\s]+)<\/command-name>/;
const TASK_NOTIFICATION_TOOL_USE_ID = /<task-notification>[\s\S]*?<tool-use-id>([^<\s]+)<\/tool-use-id>/g;

function contentBlocks(entry) {
  const content = asObject(entry.message)?.content;
  return Array.isArray(content) ? content.map(asObject) : [];
}

function* taskNotifications(value) {
  for (const notification of JSON.stringify(value ?? "").matchAll(TASK_NOTIFICATION_TOOL_USE_ID)) {
    yield { kind: "taskNotification", toolUseId: notification[1] };
  }
}

function* entryEvents(entry, skillNamesByToolUseId) {
  const content = asObject(entry.message)?.content;
  if (entry.type === "user") {
    const promptText = contentText(content).trim();
    const slashCommandName = promptText.match(SLASH_COMMAND)?.[1];
    if (slashCommandName && entry.isMeta !== true) yield { kind: "slashCommand", name: slashCommandName };
    if (!isSyntheticPrompt(promptText, entry)) yield { kind: "prompt", text: promptText };
    if (entry.isMeta === true && promptText.startsWith("Stop hook feedback:")) yield { kind: "stopFeedback", text: promptText };
    yield* taskNotifications(content);
    for (const block of contentBlocks(entry)) {
      if (block?.type !== "tool_result") continue;
      const isError = block.is_error === true;
      const skillName = skillNamesByToolUseId.get(asText(block.tool_use_id));
      if (skillName && !isError) yield { kind: "skillRun", name: skillName };
      yield { kind: "toolResult", toolUseId: asText(block.tool_use_id), text: contentText(block.content), isError };
    }
    return;
  }
  const attachment = asObject(entry.attachment);
  if (entry.type === "attachment" && attachment?.type === "queued_command") {
    yield* taskNotifications(attachment.prompt);
    return;
  }
  if (entry.type !== "assistant") return;
  const isWrittenByHarness = entry.isApiErrorMessage === true || asObject(entry.message)?.model === "<synthetic>";
  for (const block of contentBlocks(entry)) {
    if (block?.type === "text" && !isWrittenByHarness && asText(block.text).trim()) yield { kind: "reply", text: asText(block.text) };
    if (block?.type !== "tool_use") continue;
    const input = asObject(block.input) ?? {};
    if (block.name === "Skill" && typeof input.skill === "string") skillNamesByToolUseId.set(asText(block.id), input.skill);
    yield { kind: "toolUse", id: asText(block.id), name: asText(block.name), input };
  }
}

async function* claudeTranscriptEvents(transcriptPath) {
  const skillNamesByToolUseId = new Map();
  for await (const entry of transcriptEntries(transcriptPath)) {
    if (entry) yield* entryEvents(entry, skillNamesByToolUseId);
  }
}

const AGY_SLASH_COMMAND = /^\/([\w.-]+)/;
const AGY_STOP_FEEDBACK_PREFIX = "Stop hook blocked termination:";
const AGY_READ_TOOLS = new Set(["read_file", "view_file"]);
const AGY_STEP_TYPES_WITHOUT_TOOL_OUTPUT = new Set(["USER_INPUT", "PLANNER_RESPONSE", "SYSTEM_MESSAGE"]);

function agyRequestText(content) {
  return (/<USER_REQUEST>\n?([\s\S]*?)\n?<\/USER_REQUEST>/.exec(content)?.[1] ?? content).trim();
}

function* agyToolCallEvents(step, pendingToolUseIds) {
  const toolCalls = Array.isArray(step.tool_calls) ? step.tool_calls : [];
  for (const [callIndex, toolCall] of toolCalls.entries()) {
    const call = asObject(toolCall) ?? {};
    const id = `${step.step_index ?? ""}:${callIndex}`;
    const normalized = normalizePayload({ toolCall: { name: call.name, args: call.args } }, "agy");
    const input = asObject(normalized.tool_input) ?? {};
    const skillName = AGY_READ_TOOLS.has(call.name) ? skillNameAt(asText(input.file_path) || asText(input.Path) || JSON.stringify(input)) : undefined;
    if (skillName) yield { kind: "skillRun", name: skillName };
    pendingToolUseIds.push(id);
    yield { kind: "toolUse", id, name: asText(normalized.tool_name), input };
  }
}

async function* agyTranscriptEvents(transcriptPath) {
  const pendingToolUseIds = [];
  for await (const step of transcriptEntries(transcriptPath)) {
    if (!step) continue;
    const content = asText(step.content);
    if (step.type === "USER_INPUT") {
      const requestText = agyRequestText(content);
      const slashCommandName = requestText.match(AGY_SLASH_COMMAND)?.[1];
      if (requestText) yield { kind: "prompt", text: requestText };
      if (slashCommandName) yield { kind: "slashCommand", name: slashCommandName };
      continue;
    }
    if (step.type === "SYSTEM_MESSAGE" && content.includes(AGY_STOP_FEEDBACK_PREFIX)) {
      yield { kind: "stopFeedback", text: content };
      continue;
    }
    if (step.type === "PLANNER_RESPONSE") {
      if (content.trim()) yield { kind: "reply", text: content };
      yield* agyToolCallEvents(step, pendingToolUseIds);
      continue;
    }
    if (AGY_STEP_TYPES_WITHOUT_TOOL_OUTPUT.has(step.type) || pendingToolUseIds.length === 0) continue;
    yield { kind: "toolResult", toolUseId: pendingToolUseIds.shift(), text: content, isError: step.status === "ERROR" };
  }
}

const TRANSCRIPT_READERS = { claude: claudeTranscriptEvents, codex: codexRolloutEvents, agy: agyTranscriptEvents };

export async function* sessionEvents(transcriptPath, agent = declaredAgent()) {
  yield* (TRANSCRIPT_READERS[agent] ?? claudeTranscriptEvents)(transcriptPath);
}

export async function finalTurnOf(transcriptPath, agent = declaredAgent()) {
  let replyText = null;
  let stopFeedbackTexts = [];
  for await (const event of sessionEvents(transcriptPath, agent)) {
    if (event.kind === "prompt") {
      replyText = null;
      stopFeedbackTexts = [];
    }
    if (event.kind === "reply") replyText = event.text;
    if (event.kind === "stopFeedback") stopFeedbackTexts.push(event.text);
  }
  return { replyText, stopFeedbackTexts };
}

export async function finalReply(transcriptPath, agent = declaredAgent()) {
  return (await finalTurnOf(transcriptPath, agent)).replyText;
}

