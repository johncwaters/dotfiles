import { fileChangesOf } from "./agent-payload.mjs";
import { allow, denyPreToolUse, readPayload } from "./hook-io.mjs";
import { fileFormatDenials } from "./validate-file.mjs";

const MEMORY_FOLDER_RE = /[\\/]memory[\\/][^\\/]+\.md$/;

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
  const specJudgement = await specGraphJudgement(changes);
  denyAny([...denialsOrNone(() => fileFormatDenials(changes)), ...specJudgement.denials]);
  denyAny(await memoryDenials(payload, changes));
  if (specJudgement.hasLoadFailed) process.exit(1);
  allow();
} catch {
  allow();
}
