import { asObject, asText, contentText, isSyntheticPrompt, transcriptEntries } from "../skills/running-retros/lib/digest.ts";
import { declaredAgent } from "./agent-payload.mjs";
import { agyTranscriptEvents } from "../skills/running-retros/lib/agy-transcript.mjs";
import { codexRolloutEvents } from "../skills/running-retros/lib/codex-rollout.mjs";
import { piTranscriptEvents } from "../skills/running-retros/lib/pi-transcript.mjs";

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

const TRANSCRIPT_READERS = { claude: claudeTranscriptEvents, codex: codexRolloutEvents, agy: agyTranscriptEvents, pi: piTranscriptEvents };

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

