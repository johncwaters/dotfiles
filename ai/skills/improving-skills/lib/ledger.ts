import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { readRetroLedger } from "../../running-retros/lib/ledger.ts";

export const MEASURED_MODEL = process.env.SKILL_LOOP_MODEL ?? "claude-opus-5-6";
export const EVERY_SKILL = "*";
const REJECTIONS_BEFORE_REST = 3;

export type AttemptRow = { kind: "attempt"; at: string; attempt: string; skill: string; outcome: "kept" | "rejected"; hypothesis: string; reason: string; model: string; treeId: string | null; failureCount: number };
export type ComparisonRow = { kind: "comparison"; at: string; attempt: string; skill: string; caseSet: "tuning" | "heldout"; contentHash: string; verdict: "keep" | "revert" | "extend"; reasons: string[]; figures: Record<string, string>; qualityByCase: Record<string, string> };
export type AppliedRow = { kind: "applied"; at: string; attempt: string; treeIdBySkill: Record<string, string> };
export type AuditRow = { kind: "audit"; at: string; attempt: string; skills: string[]; commit: string; verdict: "PASS" | "BLOCK"; droppedRules: { rule: string; justification: string }[]; reasons: string[] };
export type RollbackRow = { kind: "rollback"; at: string; skills: string[]; commits: string[] };
export type ReleaseRow = { kind: "release"; at: string; skill: string };
export type LedgerRow = AttemptRow | ComparisonRow | AppliedRow | AuditRow | RollbackRow | ReleaseRow;
type Unstamped<Row> = Row extends LedgerRow ? Omit<Row, "at"> : never;

export type SkillFacts = { skill: string; treeId: string | null; failureCount: number; markdownBytes: number; names: string[]; isHeld: boolean };
export type SkillStatus = SkillFacts & { state: "ready" | "resting" | "held"; rejectionsInARow: number; lastAttemptAt: string | null };

export function stateDirectory(): string {
  const stateHome = process.env.XDG_STATE_HOME || path.join(os.homedir(), ".local", "state");
  return path.join(stateHome, "dotfiles", "skill-loop");
}

const ledgerPath = (): string => path.join(stateDirectory(), "ledger.jsonl");

function parseRow(line: string, lineNumber: number): LedgerRow[] {
  if (line.trim() === "") return [];
  try {
    return [JSON.parse(line) as LedgerRow];
  } catch {
    console.error(`skipped line ${lineNumber} of ${ledgerPath()}, which was cut off while it was written`);
    return [];
  }
}

export function readLedger(): LedgerRow[] {
  if (!fs.existsSync(ledgerPath())) return [];
  return fs.readFileSync(ledgerPath(), "utf8").split("\n").flatMap((line, index) => parseRow(line, index + 1));
}

export function appendLedger(row: Unstamped<LedgerRow>): void {
  fs.mkdirSync(stateDirectory(), { recursive: true });
  const lastCharacter = fs.existsSync(ledgerPath()) ? fs.readFileSync(ledgerPath(), "utf8").slice(-1) : "";
  const isCutOff = lastCharacter !== "" && lastCharacter !== "\n";
  fs.appendFileSync(ledgerPath(), `${isCutOff ? "\n" : ""}${JSON.stringify({ ...row, at: new Date().toISOString() })}\n`);
}

export function recordedFailureCounts(skills: string[]): Map<string, number> {
  const { proposals } = readRetroLedger();
  return new Map(skills.map((skill) => [skill, proposals.filter((proposal) => `${proposal.target}/`.includes(`skills/${skill}/`)).length]));
}

export function foldSkillStatus(facts: SkillFacts, rows: LedgerRow[]): SkillStatus {
  const isAbout = (skill: string): boolean => skill === EVERY_SKILL || facts.names.includes(skill);
  const attempts = rows.filter((row): row is AttemptRow => row.kind === "attempt" && isAbout(row.skill));
  const releasedAt = rows.findLast((row) => row.kind === "release" && isAbout(row.skill))?.at ?? "";
  const isRejectionUnderPresentFacts = (attempt: AttemptRow): boolean =>
    attempt.outcome === "rejected" && attempt.at > releasedAt && attempt.treeId === facts.treeId && attempt.model === MEASURED_MODEL && attempt.failureCount === facts.failureCount;
  const rejectionsInARow = attempts.length - 1 - attempts.findLastIndex((attempt) => !isRejectionUnderPresentFacts(attempt));
  const restingOrReady = rejectionsInARow >= REJECTIONS_BEFORE_REST ? "resting" : "ready";
  return { ...facts, state: facts.isHeld ? "held" : restingOrReady, rejectionsInARow, lastAttemptAt: attempts.at(-1)?.at ?? null };
}

export function nextSkill(statuses: SkillStatus[], skillsInWork: string[]): SkillStatus | null {
  const readySkills = statuses.filter((status) => status.state === "ready" && !skillsInWork.includes(status.skill));
  return readySkills.sort((first, second) =>
    (first.lastAttemptAt ?? "").localeCompare(second.lastAttemptAt ?? "") || second.markdownBytes - first.markdownBytes)[0] ?? null;
}
