import fs from "node:fs";
import path from "node:path";
import { importOrReport } from "./lazy-import.mjs";

const SKILL_REFERENCE = /(?<![\w/.~-])\/([a-z][a-z0-9-]*)(?![\w/-]|\.\w)/g;
const SKILLS_DIRECTORY = path.join(import.meta.dirname, "..", "skills");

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

function holdsChildTemplate(skillName) {
  const skillFilePath = path.join(SKILLS_DIRECTORY, skillName, "SKILL.md");
  if (!fs.existsSync(skillFilePath)) return false;
  return fs.readFileSync(skillFilePath, "utf8").includes(`Run /${skillName}`);
}

export async function childTemplateHandOffDenial(childPromptText, transcriptPath) {
  const namedSkills = new Set([...childPromptText.matchAll(SKILL_REFERENCE)].map((reference) => reference[1]));
  for (const skillName of [...namedSkills].filter(holdsChildTemplate)) {
    if (await hasSkillRunInSession(transcriptPath, skillName)) continue;
    return `This child prompt names /${skillName}, which this session never ran. Run /${skillName} first: ` +
      `its SKILL.md holds the child prompt to send, and a hand-written one drifts from it.`;
  }
  return null;
}
