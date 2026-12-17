import { importOrReport } from "./lazy-import.mjs";

export function isSkillRun(event, skillName) {
  if (event.kind === "slashCommand") return event.name === skillName;
  return event.kind === "skillRun" && event.name === skillName;
}

export async function hasSkillRunInSession(transcriptPath, skillName) {
  const sessionTranscript = await importOrReport(() => import("./session-transcript.mjs"));
  for await (const event of sessionTranscript.sessionEvents(transcriptPath)) {
    if (isSkillRun(event, skillName)) return true;
  }
  return false;
}

