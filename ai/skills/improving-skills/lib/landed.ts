import path from "node:path";
import { EVERY_SKILL, readLedger, type LedgerRow } from "./ledger.ts";
import { git, SKILLS_PATH } from "./skill-tree.ts";
import { BYTES_AN_AGENT_READS_OF_THE_RULES, RULES_SURFACE, RULES_SURFACE_IN_HISTORY, RULES_TARGET, rulesChangesAt, rulesPartsAt, rulesTreeIdAt, treeKeys } from "./target.ts";

export const MAINLINE = "origin/main";
export const START_TAG = "skill-loop-start";
export const TICKET_PREFIX = "skill-loop/";
export const AUDIT_TRAILER = "Skill-Loop-Audit";

const TICKET_PATTERN = new RegExp(`^Ticket: ${TICKET_PREFIX}([a-z][a-z0-9-]*-\\d+)$`, "m");
const RECORD_SEPARATOR = "\x1e";
const FIELD_SEPARATOR = "\x1f";

export type LandedCommit = { commit: string; committedAt: string; attempt: string | null; isAudited: boolean; revertedCommits: string[]; treeIdBySkill: Map<string, string> };
export type History = { commits: LandedCommit[]; isUndone: (commit: string) => boolean; namesOf: (skill: string) => string[] };

export const repoRoot = (): string => git(["rev-parse", "--show-toplevel"]);

export function parseCommits(revisionArguments: string[]): LandedCommit[] {
  const format = `--format=${RECORD_SEPARATOR}%H${FIELD_SEPARATOR}%cI${FIELD_SEPARATOR}%B${FIELD_SEPARATOR}`;
  const log = git(["log", "-t", "--raw", "--no-abbrev", "--no-renames", format, ...revisionArguments, "--", SKILLS_PATH, ...RULES_SURFACE_IN_HISTORY], repoRoot());
  const records = log.split(RECORD_SEPARATOR).slice(1).map((record) => record.split(FIELD_SEPARATOR));
  const rulesCommits = records.filter(([, , , changes = ""]) => RULES_SURFACE_IN_HISTORY.some((file) => changes.includes(`\t${file}\n`) || changes.endsWith(`\t${file}`))).map(([commit = ""]) => commit);
  const rulesChanges = rulesChangesAt(rulesCommits);
  return records.map(([commit = "", committedAt = "", message = "", changes = ""]) => {
    const skillTrees = Array.from(changes.matchAll(/^:\d+ \d+ [0-9a-f]+ ([0-9a-f]+) [AMD]\tai\/skills\/([^/\n]+)$/gm), (match) => [match[2], match[1]] as [string, string]);
    const rulesChange = rulesChanges.get(commit) ?? "";
    const rulesTree: [string, string][] = rulesChange === "" ? [] : [[RULES_TARGET, rulesChange]];
    return {
      commit,
      committedAt: new Date(committedAt).toISOString(),
      attempt: message.match(TICKET_PATTERN)?.[1] ?? null,
      isAudited: new RegExp(`^${AUDIT_TRAILER}: PASS `, "m").test(message),
      revertedCommits: Array.from(message.matchAll(/^This reverts commit ([0-9a-f]{40})/gm), (match) => match[1] as string),
      treeIdBySkill: new Map([...skillTrees, ...rulesTree]),
    };
  });
}

function formerNamesBySkill(range: string): Map<string, string[]> {
  const renames = git(["log", "--reverse", "-M", "--diff-filter=R", "--name-status", "--format=", range, "--", `${SKILLS_PATH}/*/SKILL.md`], repoRoot());
  const formerNames = new Map<string, string[]>();
  for (const [, before = "", after = ""] of renames.matchAll(/^R\d+\tai\/skills\/([^/]+)\/SKILL\.md\tai\/skills\/([^/]+)\/SKILL\.md$/gm)) {
    formerNames.set(after, [...(formerNames.get(after) ?? []), before, ...(formerNames.get(before) ?? [])]);
  }
  return formerNames;
}

export function readHistory(): History {
  if (git(["tag", "-l", START_TAG], repoRoot()) === "") return { commits: [], isUndone: () => false, namesOf: (skill) => [skill] };
  const range = `${START_TAG}..${MAINLINE}`;
  const commits = parseCommits([range]);
  const formerNames = formerNamesBySkill(range);
  const isUndone = (commit: string): boolean => commits.some((other) => other.revertedCommits.includes(commit) && !isUndone(other.commit));
  return { commits, isUndone, namesOf: (skill) => [skill, ...(formerNames.get(skill) ?? [])] };
}

export function fetchMainline(): void {
  git(["fetch", "--tags", "origin", "main"], repoRoot());
}

export function ensureStartTag(): void {
  if (git(["tag", "-l", START_TAG], repoRoot()) !== "") return;
  git(["tag", START_TAG, MAINLINE], repoRoot());
  git(["push", "origin", `refs/tags/${START_TAG}`], repoRoot());
}

export function isHeld(skill: string, history: History, rows: LedgerRow[] = readLedger()): boolean {
  const names = history.namesOf(skill);
  const isAbout = (rowSkills: string[]): boolean => rowSkills.includes(EVERY_SKILL) || names.some((name) => rowSkills.includes(name));
  const undoneLoopCommits = history.commits.filter(({ commit, attempt, treeIdBySkill }) => attempt !== null && names.some((name) => treeIdBySkill.has(name)) && history.isUndone(commit)).map(({ commit }) => commit);
  const revertTimes = history.commits.filter((other) => !history.isUndone(other.commit) && other.revertedCommits.some((commit) => undoneLoopCommits.includes(commit))).map(({ committedAt }) => committedAt);
  const rollbackTimes = rows.flatMap((row) => (row.kind === "rollback" && isAbout(row.skills) ? [row.at] : []));
  const releaseTimes = rows.flatMap((row) => (row.kind === "release" && isAbout([row.skill]) ? [row.at] : []));
  const newest = (times: string[]): string => times.sort().at(-1) ?? "";
  return newest([...revertTimes, ...rollbackTimes]) > newest(releaseTimes);
}

export function appliedTreeIds(rows: LedgerRow[]): Set<string> {
  return new Set(rows.flatMap((row) => (row.kind === "applied" ? Object.entries(row.treeIdBySkill).flatMap(([skill, treeId]) => treeKeys(skill, treeId)) : [])));
}

export function isFromLoop({ attempt, treeIdBySkill }: LandedCommit, appliedTrees: Set<string>): boolean {
  return attempt !== null || [...treeIdBySkill].some(([skill, treeId]) => treeKeys(skill, treeId).some((key) => appliedTrees.has(key)));
}

export function movedOnMainline(since: string, targets: string[]): string {
  if (!targets.includes(RULES_TARGET)) return git(["diff", "--name-only", since, MAINLINE, "--", ...targets.map((skill) => `${SKILLS_PATH}/${skill}`)], repoRoot());
  const partsByRevision = rulesPartsAt([since, MAINLINE]);
  return partsByRevision.get(since)?.join() === partsByRevision.get(MAINLINE)?.join() ? "" : `the code rules in ${RULES_SURFACE.join(", ")}`;
}

export function skillFilesOnMainline(): { treeIdBySkill: Map<string, string>; markdownBytesBySkill: Map<string, number> } {
  const treeIdBySkill = new Map<string, string>();
  const markdownBytesBySkill = new Map<string, number>();
  for (const line of git(["ls-tree", MAINLINE, `${SKILLS_PATH}/`], repoRoot()).split("\n")) {
    const [, , treeId = "", skillPath = ""] = line.split(/\s+/);
    treeIdBySkill.set(path.basename(skillPath), treeId);
  }
  for (const line of git(["ls-tree", "-r", "-l", MAINLINE, `${SKILLS_PATH}/`], repoRoot()).split("\n")) {
    const [, size = "0", skill = "", file = ""] = line.match(/^\S+ \S+ \S+\s+(\S+)\tai\/skills\/([^/]+)\/(.+)$/) ?? [];
    if (file.endsWith(".md")) markdownBytesBySkill.set(skill, (markdownBytesBySkill.get(skill) ?? 0) + Number(size));
  }
  const rulesTreeId = rulesTreeIdAt(MAINLINE);
  if (rulesTreeId !== null) {
    treeIdBySkill.set(RULES_TARGET, rulesTreeId);
    markdownBytesBySkill.set(RULES_TARGET, BYTES_AN_AGENT_READS_OF_THE_RULES);
  }
  return { treeIdBySkill, markdownBytesBySkill };
}
