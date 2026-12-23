import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";
import { ensureStartTag, fetchMainline, isHeld, MAINLINE, parseCommits, readHistory, repoRoot, skillFilesOnMainline, TICKET_PREFIX } from "./lib/landed.ts";
import { appendLedger, EVERY_SKILL, foldSkillStatus, MEASURED_MODEL, nextSkill, readLedger, recordedFailureCounts, stateDirectory, type AttemptRow, type SkillStatus } from "./lib/ledger.ts";
import { attemptDirectory, contentHash, exportTree, git, OWN_SKILL, readAttempt, SKILLS_PATH, touchedSkills, tracesDirectory, type Attempt } from "./lib/skill-tree.ts";

const TRANSCRIPT_INDEX_LIFETIME_MS = 24 * 60 * 60 * 1000;
const NEWEST_TRANSCRIPTS = 40;

function skillStatuses(): SkillStatus[] {
  const { treeIdBySkill, markdownBytesBySkill } = skillFilesOnMainline();
  const skills = [...markdownBytesBySkill.keys()].filter((skill) => skill !== OWN_SKILL).sort();
  const failureCounts = recordedFailureCounts(skills);
  const rows = readLedger();
  const history = readHistory();
  return skills.map((skill) => foldSkillStatus({
    skill, treeId: treeIdBySkill.get(skill) ?? null, failureCount: failureCounts.get(skill) ?? 0, markdownBytes: markdownBytesBySkill.get(skill) ?? 0,
    names: history.namesOf(skill), isHeld: isHeld(skill, history, rows),
  }, rows));
}

function printStatus(): void {
  const rows = readLedger();
  const attempts = rows.filter((row): row is AttemptRow => row.kind === "attempt");
  for (const status of skillStatuses()) {
    const own = attempts.filter((row) => row.skill === status.skill);
    const isFrozen = fs.existsSync(path.join(stateDirectory(), "cases", status.skill, "frozen.json"));
    console.log([status.skill.padEnd(26), status.state.padEnd(8), `${own.filter((row) => row.outcome === "kept").length} kept`, `${own.filter((row) => row.outcome === "rejected").length} rejected`, `${status.markdownBytes} bytes`, isFrozen ? "cases frozen" : "no cases"].join("  "));
  }
  console.log(`TOTAL ${attempts.filter((row) => row.outcome === "kept").length} kept, ${attempts.filter((row) => row.outcome === "rejected").length} rejected`);
}

function printNext(skillsInWork: string[]): void {
  const statuses = skillStatuses();
  const unknownNames = skillsInWork.filter((name) => !statuses.some((status) => status.skill === name));
  if (unknownNames.length > 0) throw new Error(`--in-work takes skill names joined by commas; not a skill on main: ${unknownNames.join(", ")}`);
  const next = nextSkill(statuses, skillsInWork);
  console.log(next ? `NEXT ${next.skill}` : "IDLE every skill is resting, held, or in work");
}

function pastAttempts(skill: string): string {
  const rows = readLedger();
  return rows.filter((row): row is AttemptRow => row.kind === "attempt" && row.skill === skill).map((row) => {
    const figures = rows.flatMap((other) => (other.kind === "comparison" && other.attempt === row.attempt ? [`  ${other.caseSet}: tokens ${other.figures.tokens}; quality ${other.figures.quality}`] : []));
    return [`- ${row.attempt} ${row.outcome}: ${row.hypothesis} (${row.reason})`, ...figures].join("\n");
  }).join("\n") || "No attempt was made on this skill yet.";
}

function start(skill: string): void {
  if (git(["status", "--porcelain"], repoRoot()) !== "") throw new Error("the worktree has uncommitted changes; land or drop them first");
  fetchMainline();
  ensureStartTag();
  const status = skillStatuses().find((candidate) => candidate.skill === skill);
  if (!status) throw new Error(`${skill} is not a shared skill the loop may edit`);
  if (status.state !== "ready") throw new Error(`${skill} is ${status.state}`);
  const workDirectory = path.join(stateDirectory(), "work");
  fs.mkdirSync(workDirectory, { recursive: true });
  const attemptNumbers = fs.readdirSync(workDirectory).flatMap((name) => {
    const [, attemptedSkill, attemptNumber] = name.match(/^(.+)-(\d+)$/) ?? [];
    return attemptedSkill === skill ? [Number(attemptNumber)] : [];
  });
  const attemptName = `${skill}-${Math.max(0, ...attemptNumbers) + 1}`;
  git(["switch", "--no-track", "-c", `skill-loop/${attemptName}`, MAINLINE], repoRoot());
  const attempt: Attempt = { attempt: attemptName, skill, baseCommit: git(["rev-parse", "HEAD"]) };
  const directory = attemptDirectory(attempt.attempt);
  exportTree("HEAD", path.join(directory, "base"));
  fs.cpSync(path.join(directory, "base", SKILLS_PATH), path.join(directory, "candidate", "skills"), { recursive: true });
  fs.cpSync(path.join(stateDirectory(), "cases", skill, "tuning"), path.join(directory, "candidate", "tuning-cases"), { recursive: true });
  const currentTraces = tracesDirectory(skill, path.join(directory, "base", SKILLS_PATH));
  if (fs.existsSync(currentTraces)) fs.cpSync(currentTraces, path.join(directory, "candidate", "traces"), { recursive: true });
  fs.writeFileSync(path.join(directory, "candidate", "past-attempts.md"), `${pastAttempts(skill)}\n`);
  fs.writeFileSync(path.join(directory, "attempt.json"), JSON.stringify(attempt));
  console.log(`STARTED ${attempt.attempt}\nproposer folder: ${path.join(directory, "candidate")}`);
}

function apply(attemptName: string): void {
  const attempt = readAttempt(attemptName);
  const touched = touchedSkills(attempt.baseSkills, attempt.candidateSkills);
  const candidateHash = contentHash(attempt.candidateSkills, touched);
  const rows = readLedger();
  const unproven = touched.filter((skill) => !rows.some((row) => row.kind === "comparison" && row.caseSet === "heldout" && row.verdict === "keep" && row.skill === skill && row.contentHash === candidateHash));
  if (touched.length === 0 || unproven.length > 0) throw new Error(`no held-out keep for: ${unproven.join(", ") || "an unchanged candidate"}`);
  const root = repoRoot();
  fetchMainline();
  const movedUnderneath = git(["diff", "--name-only", attempt.baseCommit, MAINLINE, "--", ...touched.map((skill) => `${SKILLS_PATH}/${skill}`)], root);
  if (movedUnderneath !== "") throw new Error(`these files changed on main since the attempt started; leave this attempt unrecorded and start again:\n${movedUnderneath}`);
  if (parseCommits(["-1", "HEAD"])[0]?.attempt === attemptName) git(["reset", "--soft", "HEAD^"], root);
  for (const skill of touched) {
    const tracked = git(["ls-files", `${SKILLS_PATH}/${skill}`], root).split("\n").filter(Boolean);
    for (const file of tracked) fs.rmSync(path.join(root, file));
    const candidateSkill = path.join(attempt.candidateSkills, skill);
    if (fs.existsSync(candidateSkill)) fs.cpSync(candidateSkill, path.join(root, SKILLS_PATH, skill), { recursive: true });
  }
  appendLedger({ kind: "applied", attempt: attemptName, treeIdBySkill: workingTreeIds(touched) });
  console.log(git(["status", "--short"], root));
}

function workingTreeIds(skills: string[]): Record<string, string> {
  const indexDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "skill-index-"));
  const run = (args: string[]): string => execFileSync("git", args, { cwd: repoRoot(), encoding: "utf8", env: { ...process.env, GIT_INDEX_FILE: path.join(indexDirectory, "index") } }).trim();
  try {
    run(["add", "-A", "--", SKILLS_PATH]);
    const keptSkills = skills.filter((skill) => fs.existsSync(path.join(repoRoot(), SKILLS_PATH, skill, "SKILL.md")));
    return Object.fromEntries(keptSkills.map((skill) => [skill, run(["write-tree", `--prefix=${SKILLS_PATH}/${skill}/`])]));
  } finally {
    fs.rmSync(indexDirectory, { recursive: true, force: true });
  }
}

function adopt(attemptName: string): void {
  const { attempt, skill, directory, baseDirectory, candidateSkills } = readAttempt(attemptName);
  if (parseCommits(["-1", "HEAD"])[0]?.attempt !== attemptName) throw new Error(`HEAD is not the commit of ${attemptName}; it needs the trailer "Ticket: ${TICKET_PREFIX}${attemptName}"`);
  const exported = fs.mkdtempSync(path.join(os.tmpdir(), "skill-adopt-"));
  try {
    fs.rmSync(baseDirectory, { recursive: true, force: true });
    exportTree("HEAD^", baseDirectory);
    fs.writeFileSync(path.join(directory, "attempt.json"), JSON.stringify({ attempt, skill, baseCommit: git(["rev-parse", "HEAD^"]) }));
    exportTree("HEAD", exported);
    fs.rmSync(candidateSkills, { recursive: true, force: true });
    fs.cpSync(path.join(exported, SKILLS_PATH), candidateSkills, { recursive: true });
  } finally {
    fs.rmSync(exported, { recursive: true, force: true });
  }
  console.log(`ADOPTED the committed skills as the candidate of ${attemptName}; measure it again`);
}

function record(attemptName: string, outcome: string, hypothesis: string, reason: string): void {
  if (outcome !== "kept" && outcome !== "rejected") throw new Error("the outcome is kept or rejected");
  if (!hypothesis || !reason) throw new Error("record needs --hypothesis and --reason");
  const { skill } = readAttempt(attemptName);
  fetchMainline();
  if (outcome === "kept" && !readHistory().commits.some((commit) => commit.attempt === attemptName)) throw new Error(`${attemptName} is not on main, so it was not kept; run audit.ts promote first`);
  appendLedger({ kind: "attempt", attempt: attemptName, skill, outcome, hypothesis, reason, model: MEASURED_MODEL, treeId: skillFilesOnMainline().treeIdBySkill.get(skill) ?? null, failureCount: recordedFailureCounts([skill]).get(skill) ?? 0 });
  const status = skillStatuses().find((candidate) => candidate.skill === skill);
  console.log(`RECORDED ${attemptName} ${outcome}; ${skill} is ${status?.state ?? "retired"}`);
}

function transcriptIndex(): Record<string, string[]> {
  const indexPath = path.join(stateDirectory(), "transcripts-by-skill.json");
  if (fs.existsSync(indexPath) && Date.now() - fs.statSync(indexPath).mtimeMs < TRANSCRIPT_INDEX_LIFETIME_MS) {
    return JSON.parse(fs.readFileSync(indexPath, "utf8")) as Record<string, string[]>;
  }
  const skillUse = String.raw`"name":"Skill","input":\{"skill":"[a-z-]+"|<command-name>/?[a-z-]+</command-name>`;
  const search = spawnSync("rg", ["-o", "-n", "--no-heading", "-g", "*.jsonl", skillUse, path.join(os.homedir(), ".claude", "projects")], { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
  if (search.error) throw search.error;
  const linesBySkill = Object.fromEntries([...skillFilesOnMainline().markdownBytesBySkill.keys()].map((skill): [string, string[]] => [skill, []]));
  for (const match of search.stdout.split("\n")) {
    const [, location = "", skill = ""] = match.match(/^(.+?\.jsonl:\d+):.*?([a-z-]+)(?:"|<\/command-name>)$/) ?? [];
    if (Object.hasOwn(linesBySkill, skill)) linesBySkill[skill]?.push(location);
  }
  fs.mkdirSync(stateDirectory(), { recursive: true });
  fs.writeFileSync(indexPath, JSON.stringify(linesBySkill));
  return linesBySkill;
}

function printTranscripts(skill: string): void {
  const modifiedAtMs = (location: string): number => fs.statSync(location.slice(0, location.lastIndexOf(":")), { throwIfNoEntry: false })?.mtimeMs ?? 0;
  const locations = (transcriptIndex()[skill] ?? []).map((location) => ({ location, at: modifiedAtMs(location) })).sort((first, second) => second.at - first.at).map(({ location }) => location);
  console.log(locations.slice(0, NEWEST_TRANSCRIPTS).join("\n") || `no session on this machine ran ${skill}; write its cases from the skill's own text`);
}

function release(skill: string): void {
  appendLedger({ kind: "release", skill: skill === "all" ? EVERY_SKILL : skill });
  console.log(`RELEASED ${skill}`);
}

function main(): void {
  const { positionals: [command = "status", target = "", outcome = ""], values } = parseArgs({
    allowPositionals: true,
    options: { hypothesis: { type: "string", default: "" }, reason: { type: "string", default: "" }, "in-work": { type: "string", default: "" } },
  });
  const commands: Record<string, () => void> = {
    status: printStatus,
    next: () => printNext([...values["in-work"].split(","), target, outcome].filter(Boolean)),
    start: () => start(target),
    apply: () => apply(target),
    adopt: () => adopt(target),
    record: () => record(target, outcome, values.hypothesis, values.reason),
    transcripts: () => printTranscripts(target),
    release: () => release(target),
  };
  const run = commands[command];
  if (!run) throw new Error(`unknown command ${command}; use one of ${Object.keys(commands).join(", ")}`);
  run();
}

try {
  main();
} catch (error) {
  console.error((error as Error).message);
  process.exitCode = 1;
}
