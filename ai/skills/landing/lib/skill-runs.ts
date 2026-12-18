import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { sessionEvents } from "../../../hooks/session-transcript.mjs";
import { isSkillRun } from "../../../hooks/skill-run.mjs";

const WINDOW_DAYS = 90;
const DAY_MS = 24 * 60 * 60 * 1000;
const DEVBOX_TIMEOUT_MS = 10 * 60 * 1000;
const LIVE_DOTFILES = path.join(homedir(), ".dotfiles");
const SKILL_NAME = /^[A-Za-z0-9_][\w.-]*$/;
const NO_DEVBOX_EXIT_CODE = 4;

export type SkillRunCount = { skill: string; local: number; devbox: number; sinceDate: string };
export type DevboxCounts = { counts: Record<string, number> } | { unreachable: string };

function transcriptRoots(): { root: string; agent: string; fileName: RegExp }[] {
  return [
    { root: path.join(homedir(), ".claude", "projects"), agent: "claude", fileName: /\.jsonl$/ },
    { root: path.join(homedir(), ".codex", "sessions"), agent: "codex", fileName: /\.jsonl$/ },
    { root: path.join(homedir(), ".gemini", "antigravity-cli", "brain"), agent: "agy", fileName: /(^|\/)transcript\.jsonl$/ },
  ];
}

function invocationMarkers(skill: string, agent: string): string[] {
  if (agent === "codex") return [`skills/${skill}/SKILL.md`];
  if (agent === "agy") return [`skills/${skill}/SKILL.md`, `/${skill}`];
  return [`"skill":"${skill}"`, `<command-name>/${skill}<`, `<command-name>${skill}<`];
}

function transcriptsSince(root: string, fileName: RegExp, sinceMs: number): string[] {
  if (!fs.existsSync(root)) return [];
  return fs.readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((relativePath) => fileName.test(relativePath))
    .map((relativePath) => path.join(root, relativePath))
    .filter((transcriptPath) => fs.statSync(transcriptPath).mtimeMs >= sinceMs);
}

async function hasSkillRun(transcriptPath: string, agent: string, skill: string): Promise<boolean> {
  for await (const event of sessionEvents(transcriptPath, agent)) {
    if (isSkillRun(event, skill)) return true;
  }
  return false;
}

export function windowStartDate(): string {
  return new Date(Date.now() - WINDOW_DAYS * DAY_MS).toISOString().slice(0, 10);
}

export async function countLocalSkillRuns(skills: string[]): Promise<Record<string, number>> {
  const sinceMs = Date.now() - WINDOW_DAYS * DAY_MS;
  const countsBySkill: Record<string, number> = Object.fromEntries(skills.map((skill) => [skill, 0]));
  for (const { root, agent, fileName } of transcriptRoots()) {
    for (const transcriptPath of transcriptsSince(root, fileName, sinceMs)) {
      const transcript = fs.readFileSync(transcriptPath);
      for (const skill of skills) {
        const isNamed = invocationMarkers(skill, agent).some((marker) => transcript.includes(marker));
        if (isNamed && (await hasSkillRun(transcriptPath, agent, skill))) countsBySkill[skill] += 1;
      }
    }
  }
  return countsBySkill;
}

export function countDevboxSkillRuns(skills: string[]): DevboxCounts {
  const remoteCount = `source "$1/devbox/lib.sh" || exit ${NO_DEVBOX_EXIT_CODE}
resolveDevboxWorkspace || { echo "this machine reaches no devbox: $devboxSkipReason" >&2; exit ${NO_DEVBOX_EXIT_CODE}; }
runDevboxSsh node .dotfiles/ai/skills/landing/lib/skill-runs.ts --local --json "\${@:2}"`;
  const ssh = spawnSync("bash", ["-c", remoteCount, "bash", LIVE_DOTFILES, ...skills], { encoding: "utf8", timeout: DEVBOX_TIMEOUT_MS });
  if (ssh.status !== 0) {
    const reason = ssh.stderr?.trim() || ssh.error?.message || `exit ${ssh.status}`;
    const reasonLines = reason.split("\n").map((line) => line.trim()).filter(Boolean);
    return { unreachable: reasonLines.find((line) => /error/i.test(line)) ?? reasonLines.at(-1) ?? reason };
  }
  try {
    const remoteCounts = JSON.parse(ssh.stdout.trim().split("\n").pop() ?? "") as SkillRunCount[];
    return { counts: Object.fromEntries(remoteCounts.map((count) => [count.skill, count.local])) };
  } catch {
    return { unreachable: `unreadable devbox output: ${ssh.stdout.trim().slice(0, 200)}` };
  }
}

async function main(argv: string[]): Promise<number> {
  const isLocalOnly = argv.includes("--local");
  const isJson = argv.includes("--json");
  const skills = argv.filter((argument) => !argument.startsWith("--"));
  if (skills.length === 0 || !skills.every((skill) => SKILL_NAME.test(skill))) {
    process.stderr.write("usage: skill-runs.ts [--local] [--json] <skill>...\n");
    return 2;
  }
  const localCounts = await countLocalSkillRuns(skills);
  const devboxCounts: DevboxCounts = isLocalOnly ? { counts: {} } : countDevboxSkillRuns(skills);
  if ("unreachable" in devboxCounts) {
    process.stderr.write(`devbox unreachable: ${devboxCounts.unreachable}\n`);
    return 3;
  }
  const sinceDate = windowStartDate();
  const counts: SkillRunCount[] = skills.map((skill) => ({ skill, local: localCounts[skill], devbox: devboxCounts.counts[skill] ?? 0, sinceDate }));
  const citations = counts.map((count) => `Skill-runs: ${count.skill} ${count.local + count.devbox} since ${sinceDate} (local ${count.local}, devbox ${count.devbox})`);
  process.stdout.write(isJson ? `${JSON.stringify(counts)}\n` : `${citations.join("\n")}\n`);
  return 0;
}

const isRunDirectly = Boolean(process.argv[1]) && fs.realpathSync(process.argv[1]) === fs.realpathSync(fileURLToPath(import.meta.url));
if (isRunDirectly) process.exitCode = await main(process.argv.slice(2));
