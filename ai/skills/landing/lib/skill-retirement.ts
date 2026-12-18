import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { Git } from "./git.ts";

const SKILL_FILE = /(?:^|\/)skills\/([^/]+)\/SKILL\.md$/;
const SKILL_RUNS_SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "skill-runs.ts");
const RECOUNT_TIMEOUT_MS = 15 * 60 * 1000;
const COUNTABLE_SKILL_NAME = /^[A-Za-z0-9_][\w.-]*$/;

function retiredSkillNames(git: Git, stampedPaths: string[]): string[] {
  if (git.isHeadUnborn()) return [];
  const scope = stampedPaths.length > 0 ? ["--", ...stampedPaths] : [];
  const deletedPaths = git.run(["diff", "-z", "--name-only", "--no-renames", "--diff-filter=D", "HEAD", ...scope]).stdout.split("\0");
  return [...new Set(deletedPaths.map((deletedPath) => SKILL_FILE.exec(deletedPath)?.[1]).filter((name): name is string => Boolean(name)))].sort();
}

function citesZeroRuns(message: string, skill: string): boolean {
  return message.split("\n").some((line) => line.trim().startsWith(`Skill-runs: ${skill} 0 since `));
}

export function skillRetirementErrors(git: Git, stampedPaths: string[], message: string): string[] {
  const retiredSkills = retiredSkillNames(git, stampedPaths);
  if (retiredSkills.length === 0) return [];
  const uncountableSkills = retiredSkills.filter((skill) => !COUNTABLE_SKILL_NAME.test(skill));
  if (uncountableSkills.length > 0) {
    return [`deleting SKILL.md for ${uncountableSkills.length} skill folder(s) whose name is not letters, digits, '.', '_', or '-' cannot be counted; the carbon unit commits that deletion by hand`];
  }
  const recountCommand = `node ${SKILL_RUNS_SCRIPT} ${retiredSkills.join(" ")}`;
  const uncitedSkills = retiredSkills.filter((skill) => !citesZeroRuns(message, skill));
  if (uncitedSkills.length > 0) {
    return [`deleting SKILL.md for ${uncitedSkills.join(", ")} needs its zero-run line: run \`${recountCommand}\` and paste each \`Skill-runs:\` line it prints into the message body, above the trailer block; a skill with runs stays`];
  }
  const recount = spawnSync("node", [SKILL_RUNS_SCRIPT, "--json", ...retiredSkills], { encoding: "utf8", timeout: RECOUNT_TIMEOUT_MS });
  if (recount.status !== 0) {
    return [`could not recount runs of ${retiredSkills.join(", ")} (${(recount.stderr || recount.error?.message || "").trim()}); start the devbox and land again`];
  }
  const retiredAfterRecount = retiredSkillNames(git, stampedPaths);
  if (retiredAfterRecount.join("\n") !== retiredSkills.join("\n")) {
    return ["the set of deleted SKILL.md files changed while runs were recounted; land again"];
  }
  const counts = JSON.parse(recount.stdout) as { skill: string; local: number; devbox: number }[];
  return counts
    .filter((count) => count.local + count.devbox > 0)
    .map((count) => `${count.skill} ran in ${count.local + count.devbox} sessions in 90 days (local ${count.local}, devbox ${count.devbox}); keep it`);
}
