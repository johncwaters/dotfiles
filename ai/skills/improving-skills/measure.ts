import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";
import { secretMatches } from "../landing/lib/workspace.ts";
import { assertNothingCopied, textsUnder, versionTextPath, withoutHiddenCaseNames } from "./lib/case-text.ts";
import { judgeCandidate, type CaseRuns, type Interval, type Run, type Verdict } from "./lib/keep-rule.ts";
import { START_TAG } from "./lib/landed.ts";
import { appendLedger, MEASURED_MODEL, stateDirectory } from "./lib/ledger.ts";
import { assertHouseRules, attemptDirectory, contentHash, createBundle, exportTree, filesUnder, git, hashFiles, markdownBytes, readAttempt, SKILLS_PATH, touchedSkills, tracesDirectory } from "./lib/skill-tree.ts";

const JUDGE_MODEL = "claude-sonnet-5-6";
const EFFORT = "medium";
const SESSION_NOTE = "Shell commands in this session have a fixed network allowlist: a call that passes allowed_domains is refused, so leave that parameter out.";
const FEWEST_FREE_BYTES = Number(process.env.SKILL_LOOP_FEWEST_FREE_BYTES ?? 1.5e9);
const MEMORY_CHECK_INTERVAL_MS = 15_000;
const MEMORY_DEADLINE_MS = 60 * 60 * 1000;
const RUNS_PER_ROUND = 3;
const FULL_RUNS = 9;
const FEWEST_CASES = { tuning: 3, heldout: 4 } as const;
const EVAL_DEADLINE_MS = 3 * 60 * 60 * 1000;

type CaseSet = keyof typeof FEWEST_CASES;
type MeasuredRun = Run & { failures: string[] };
type MeasuredCase = { caseName: string; runs: MeasuredRun[] };
type Round = { cases: MeasuredCase[]; unmeasured: string[] };
type Version = { baseDirectory: string; skillsDirectory: string };
type EvalRun = { score: number; durationSeconds: number; error: string | null; tracePath: string; skippedPaidGraders?: boolean; graders: { name: string; passed: boolean; explanation?: string }[] };
type EvalReport = { cases: { name: string; arms: { with: EvalRun[] } }[]; errorText: string };

const claudeBinary = fs.realpathSync(execFileSync("which", ["claude"], { encoding: "utf8" }).trim());
const measurementSetup = [MEASURED_MODEL, JUDGE_MODEL, EFFORT, path.basename(claudeBinary), SESSION_NOTE].join(" ");

const unfinishedWork = new Set<() => void>();
for (const [signal, exitCode] of [["SIGINT", 130], ["SIGTERM", 143]] as const) {
  process.once(signal, () => {
    for (const abandon of unfinishedWork) abandon();
    process.exit(exitCode);
  });
}

const casesDirectory = (skill: string, caseSet?: CaseSet): string => path.join(stateDirectory(), "cases", skill, caseSet ?? "");
const caseNamesOf = (skill: string, caseSet: CaseSet): string[] => fs.readdirSync(casesDirectory(skill, caseSet)).sort();

function runsAtOnce(): number {
  const spareGigabytes = os.freemem() / 1e9;
  return Math.min(3, Math.max(1, Math.floor((spareGigabytes - 2) / 0.7)));
}

async function waitForMemory(): Promise<void> {
  const deadline = Date.now() + MEMORY_DEADLINE_MS;
  while (os.freemem() < FEWEST_FREE_BYTES) {
    if (Date.now() > deadline) throw new Error("other work left this machine short of memory for an hour");
    await sleep(MEMORY_CHECK_INTERVAL_MS);
  }
}

function tokensInMessages(lines: string[]): number {
  const usageByMessage = new Map<string, Record<string, unknown>>();
  for (const line of lines.filter((candidate) => candidate.includes('"usage"') && candidate.includes('"assistant"'))) {
    const { message } = JSON.parse(line) as { message?: { id?: string; usage?: Record<string, unknown> } };
    if (message?.id && message.usage) usageByMessage.set(message.id, message.usage);
  }
  const counted = ["input_tokens", "output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];
  return [...usageByMessage.values()].reduce((sum, usage) => sum + counted.reduce((subtotal, name) => subtotal + Number(usage[name] ?? 0), 0), 0);
}

function tokensInTrace(tracePath: string): number {
  const lines = fs.readFileSync(tracePath, "utf8").split("\n").filter(Boolean);
  const resultLine = lines.findLast((line) => line.includes('"modelUsage"'));
  if (!resultLine) return tokensInMessages(lines);
  const { modelUsage } = JSON.parse(resultLine) as { modelUsage: Record<string, Record<string, number>> };
  return Object.values(modelUsage).reduce((sum, usage) =>
    sum + (usage.inputTokens ?? 0) + (usage.outputTokens ?? 0) + (usage.cacheReadInputTokens ?? 0) + (usage.cacheCreationInputTokens ?? 0), 0);
}

function runPluginEval(runDirectory: string, runs: number): Promise<EvalReport> {
  const reportPath = path.join(runDirectory, "o.json");
  const child = spawn(claudeBinary, [
    "plugin", "eval", path.join(runDirectory, "b"), "--ablation", "none", "--runs", String(runs), "-j", String(runsAtOnce()),
    "--model", MEASURED_MODEL, "--judge-model", JUDGE_MODEL, "--threshold", "0", "--trust-plugin", "--scaffold", "--keep-temp", "--no-publish",
    "--output-dir", path.join(runDirectory, "o"), "--json", reportPath, "--allow-tools", "Bash", "Write", "Edit",
  ], { env: { ...process.env, TMPDIR: path.join(runDirectory, "t"), CLAUDE_CODE_EFFORT_LEVEL: EFFORT, DISABLE_AUTOUPDATER: "1" }, stdio: ["ignore", "ignore", "pipe"], timeout: EVAL_DEADLINE_MS });
  const stopChild = (): void => { child.kill("SIGTERM"); };
  unfinishedWork.add(stopChild);
  let errorText = "";
  child.stderr.on("data", (chunk: Buffer) => { errorText = (errorText + chunk.toString()).slice(-4000); });
  return new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("close", (exitCode) => {
      unfinishedWork.delete(stopChild);
      if (!fs.existsSync(reportPath)) return reject(new Error(`the eval runner exited ${exitCode} without a report: ${errorText}`));
      resolve({ ...JSON.parse(fs.readFileSync(reportPath, "utf8")) as EvalReport, errorText });
    });
  });
}

function measuredRun(run: EvalRun): MeasuredRun | string {
  if (run.graders.length === 0 || run.error === "interrupted") return run.error ?? "no grader ran";
  const brokenGrader = run.graders.find((grader) => grader.explanation?.startsWith("grader threw"));
  if (brokenGrader?.explanation) return brokenGrader.explanation;
  if (run.skippedPaidGraders) return "the judge was skipped";
  const tokens = tokensInTrace(run.tracePath);
  if (tokens === 0) return `its trace holds no token count (${run.error ?? "no error reported"})`;
  const failures = run.graders.filter((grader) => !grader.passed).map((grader) => `${grader.name}: ${grader.explanation ?? "failed"}`);
  return { score: run.score, tokens, seconds: run.durationSeconds, failures: run.error ? [run.error, ...failures] : failures };
}

function readRound(report: EvalReport, caseNames: string[], requestedRuns: number): Round {
  const round: Round = { cases: [], unmeasured: [] };
  for (const caseName of caseNames) {
    const reportedRuns = report.cases.find((entry) => entry.name === caseName)?.arms.with ?? [];
    const outcomes = reportedRuns.map(measuredRun);
    const problems = outcomes.filter((outcome) => typeof outcome === "string");
    round.cases.push({ caseName, runs: outcomes.filter((outcome) => typeof outcome !== "string") });
    round.unmeasured.push(...problems.map((problem) => `${caseName}: ${problem}`));
    if (reportedRuns.length < requestedRuns) round.unmeasured.push(`${caseName}: the runner reported ${reportedRuns.length} of ${requestedRuns} runs: ${report.errorText.slice(-500)}`);
  }
  return round;
}

function keepTraces(report: EvalReport, destination: string, caseNames: string[]): void {
  fs.mkdirSync(destination, { recursive: true });
  const gradedRunsByCase = new Map(report.cases.map(({ name, arms }) => [name, arms.with.filter((run) => run.graders.length > 0 && fs.existsSync(run.tracePath))]));
  for (const traceFile of fs.readdirSync(destination)) {
    const caseName = traceFile.replace(/-\d+\.jsonl$/, "");
    const isReplaced = (gradedRunsByCase.get(caseName)?.length ?? 0) > 0;
    if (isReplaced || !caseNames.includes(caseName)) fs.rmSync(path.join(destination, traceFile));
  }
  for (const [caseName, runs] of gradedRunsByCase) runs.forEach((run, index) => fs.copyFileSync(run.tracePath, path.join(destination, `${caseName}-${index + 1}.jsonl`)));
}

function removeRunDirectory(runDirectory: string): void {
  spawnSync("chmod", ["-R", "u+rwX", runDirectory]);
  fs.rmSync(runDirectory, { recursive: true, force: true });
}

function removeAbandonedRuns(cacheRoot: string): void {
  for (const name of fs.readdirSync(cacheRoot).filter((entry) => /^r\w{6}$/.test(entry))) {
    const runDirectory = path.join(cacheRoot, name);
    if (Date.now() - fs.statSync(runDirectory).mtimeMs > 2 * EVAL_DEADLINE_MS) removeRunDirectory(runDirectory);
  }
}

function addCaseToBundle(caseDirectory: string, bundledCase: string): void {
  fs.cpSync(caseDirectory, bundledCase, { recursive: true });
  const promptPath = path.join(bundledCase, "prompt.md");
  const prompt = fs.readFileSync(promptPath, "utf8");
  const promptAfterOpening = prompt.startsWith("---\n") ? prompt.slice("---\n".length) : `---\n${prompt}`;
  fs.writeFileSync(promptPath, `---\nappend_system_prompt: ${JSON.stringify(SESSION_NOTE)}\n${promptAfterOpening}`);
}

async function measureVersion(version: Version, skill: string, caseSet: CaseSet, caseNames: string[], runs: number): Promise<Round> {
  await waitForMemory();
  const cacheRoot = path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache"), "skill-evals");
  fs.mkdirSync(cacheRoot, { recursive: true });
  removeAbandonedRuns(cacheRoot);
  const runDirectory = fs.mkdtempSync(path.join(cacheRoot, "r"));
  const cleanUp = (): void => removeRunDirectory(runDirectory);
  unfinishedWork.add(cleanUp);
  try {
    fs.mkdirSync(path.join(runDirectory, "t"));
    createBundle(version.baseDirectory, version.skillsDirectory, path.join(runDirectory, "b"));
    for (const caseName of caseNames) addCaseToBundle(path.join(casesDirectory(skill, caseSet), caseName), path.join(runDirectory, "b", "evals", caseName));
    const report = await runPluginEval(runDirectory, runs);
    if (caseSet === "tuning") {
      const traceDirectory = tracesDirectory(skill, contentHash(version.skillsDirectory, [skill]));
      keepTraces(report, traceDirectory, caseNamesOf(skill, caseSet));
      const ownSkills = touchedSkills(path.join(version.baseDirectory, SKILLS_PATH), version.skillsDirectory);
      const ownTexts = ownSkills.flatMap((name) => textsUnder(path.join(version.skillsDirectory, name)));
      fs.writeFileSync(versionTextPath(traceDirectory), [...textsUnder(version.baseDirectory), ...ownTexts].join("\n"));
    }
    return readRound(report, caseNames, runs);
  } finally {
    cleanUp();
    unfinishedWork.delete(cleanUp);
  }
}

const fewestRuns = (cases: MeasuredCase[]): number => (cases.length === 0 ? 0 : Math.min(...cases.map((entry) => entry.runs.length)));

function mergeRuns(earlier: MeasuredCase[], later: MeasuredCase[]): MeasuredCase[] {
  const laterRunsByCase = new Map(later.map((entry) => [entry.caseName, entry.runs]));
  return earlier.map((entry) => ({ caseName: entry.caseName, runs: [...entry.runs, ...(laterRunsByCase.get(entry.caseName) ?? [])] }));
}

async function measureUpTo(targetRuns: number, measured: MeasuredCase[], version: Version, skill: string, caseSet: CaseSet): Promise<Round> {
  let cases = mergeRuns(caseNamesOf(skill, caseSet).map((caseName) => ({ caseName, runs: [] })), measured);
  const missingRunsOf = ({ runs }: MeasuredCase): number => Math.max(0, targetRuns - runs.length);
  const casesByMissingRuns = Map.groupBy(cases.filter((entry) => missingRunsOf(entry) > 0), missingRunsOf);
  for (const [missingRuns, unfinished] of casesByMissingRuns) {
    const round = await measureVersion(version, skill, caseSet, unfinished.map((entry) => entry.caseName), missingRuns).catch((error: Error): Round => ({ cases: [], unmeasured: [error.message] }));
    cases = mergeRuns(cases, round.cases);
    if (round.unmeasured.length > 0) return { cases, unmeasured: round.unmeasured };
  }
  return { cases, unmeasured: [] };
}

function assertMeasured(rounds: Round[], skill: string): void {
  const unmeasured = rounds.flatMap((round) => round.unmeasured);
  if (unmeasured.length > 0) throw new Error(`NOT_MEASURED, which is no verdict:\n${withoutHiddenCaseNames(unmeasured.join("\n"), skill)}`);
}

const casesHash = (skill: string): string =>
  hashFiles(casesDirectory(skill), [...filesUnder(casesDirectory(skill, "tuning")), ...filesUnder(casesDirectory(skill, "heldout"))]);

function assertFrozen(skill: string): string {
  const frozenPath = path.join(casesDirectory(skill), "frozen.json");
  if (!fs.existsSync(frozenPath)) throw new Error(`${skill} has no frozen cases; write them with subskills/cases.md, then run freeze`);
  const { hash } = JSON.parse(fs.readFileSync(frozenPath, "utf8")) as { hash: string };
  if (hash !== casesHash(skill)) throw new Error(`the frozen cases of ${skill} were edited; restore them or freeze a new set on purpose`);
  return hash;
}

function caseProblems(skill: string, caseSet: CaseSet): string[] {
  const directory = casesDirectory(skill, caseSet);
  const caseDirectories = fs.existsSync(directory) ? fs.readdirSync(directory) : [];
  const nameInYaml = (name: string): string => {
    const yamlPath = path.join(directory, name, "case.yaml");
    return (fs.existsSync(yamlPath) ? fs.readFileSync(yamlPath, "utf8").match(/^name:\s*["']?(.*?)["']?\s*$/m)?.[1] : null) ?? name;
  };
  const tellingNames = caseSet === "heldout" ? caseDirectories.filter((name) => !/^heldout-\d+$/.test(name)) : [];
  const incomplete = caseDirectories.filter((name) => !fs.existsSync(path.join(directory, name, "prompt.md")) || filesUnder(path.join(directory, name, "graders")).length === 0);
  const firingGraders = filesUnder(directory).filter((file) => path.basename(path.dirname(file)) === "graders" && /^tool:\s*Skill\s*$/m.test(fs.readFileSync(file, "utf8")));
  const casesWithOwnSystemPrompt = filesUnder(directory).filter((file) => ["prompt.md", "case.yaml"].includes(path.basename(file)) && /^\s*append_system_prompt\s*:/m.test(fs.readFileSync(file, "utf8")));
  const textLines = filesUnder(directory).flatMap((file) => fs.readFileSync(file, "utf8").split("\n").map((text, index) => ({ filePath: file, lineNumber: index + 1, text })));
  return [
    ...(caseDirectories.length < FEWEST_CASES[caseSet] ? [`${caseSet} needs at least ${FEWEST_CASES[caseSet]} cases, has ${caseDirectories.length}`] : []),
    ...tellingNames.map((name) => `heldout/${name} can tell a worker what the hidden case tests; name the folder heldout-1, heldout-2, and so on, and its case.yaml the same`),
    ...caseDirectories.filter((name) => nameInYaml(name) !== name).map((name) => `${caseSet}/${name} is called ${nameInYaml(name)} in its case.yaml, and the runner reports it by that name; make it ${name}`),
    ...incomplete.map((name) => `${caseSet}/${name} lacks prompt.md or a grader`),
    ...firingGraders.map((file) => `${path.relative(directory, file)} grades whether the skill fired, which would block every retirement`),
    ...casesWithOwnSystemPrompt.map((file) => `${path.relative(directory, file)} sets append_system_prompt, which every measured case already gets from measure.ts; say it in the prompt`),
    ...secretMatches(textLines).map((match) => `holds a credential: ${match}`),
  ];
}

function freeze(skill: string): void {
  const problems = [...caseProblems(skill, "tuning"), ...caseProblems(skill, "heldout")];
  if (problems.length > 0) throw new Error(`cases of ${skill} cannot be frozen:\n${problems.join("\n")}`);
  fs.writeFileSync(path.join(casesDirectory(skill), "frozen.json"), JSON.stringify({ hash: casesHash(skill), at: new Date().toISOString() }));
  console.log(`FROZEN ${skill}`);
}

const average = (values: number[]): number => values.reduce((sum, value) => sum + value, 0) / values.length;
const averageOf = (cases: MeasuredCase[], measure: keyof Run): number => average(cases.map((entry) => average(entry.runs.map((run) => run[measure]))));

function printCases(cases: MeasuredCase[]): void {
  for (const { caseName, runs } of cases.filter((entry) => entry.runs.length > 0)) {
    console.log(`  ${caseName}: quality ${runs.map((run) => run.score.toFixed(2)).join(" ")}, tokens ${Math.round(average(runs.map((run) => run.tokens)))}`);
    for (const failure of new Set(runs.flatMap((run) => run.failures))) console.log(`    ${failure.replace(/\s+/g, " ").slice(0, 300)}`);
  }
}

async function measureBaseline(version: Version, skill: string, caseSet: CaseSet): Promise<Round> {
  const treeId = git(["rev-parse", "HEAD:ai"], git(["rev-parse", "--show-toplevel"]));
  const directory = casesDirectory(skill, caseSet);
  const storedCases = caseNamesOf(skill, caseSet).map((caseName) => ({
    caseName, runsPath: path.join(stateDirectory(), "baselines", skill, caseSet, `${caseName}.json`),
    key: `${treeId}:${hashFiles(directory, filesUnder(path.join(directory, caseName)))}:${measurementSetup}`,
  }));
  const measured = storedCases.map(({ caseName, runsPath, key }) => ({ caseName, runs: readStoredRuns<MeasuredCase>(runsPath, key)?.runs ?? [] }));
  const round = await measureUpTo(RUNS_PER_ROUND, measured, version, skill, caseSet);
  for (const { caseName, runsPath, key } of storedCases) storeRuns(runsPath, key, { runs: round.cases.find((entry) => entry.caseName === caseName)?.runs ?? [] });
  return round;
}

async function baseline(skill: string): Promise<void> {
  const treeDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "skill-baseline-"));
  try {
    exportTree("HEAD", treeDirectory);
    const version: Version = { baseDirectory: treeDirectory, skillsDirectory: path.join(treeDirectory, SKILLS_PATH) };
    for (const caseSet of ["tuning", "heldout"] as const) {
      console.log(caseSet);
      const round = await measureBaseline(version, skill, caseSet);
      printCases(round.cases);
      assertMeasured([round], skill);
    }
  } finally {
    fs.rmSync(treeDirectory, { recursive: true, force: true });
  }
}

function anchorTreeDirectory(): string {
  const anchorTree = path.join(stateDirectory(), "anchor-tree");
  if (fs.existsSync(anchorTree)) return anchorTree;
  const unfinishedTree = fs.mkdtempSync(`${anchorTree}-`);
  exportTree(START_TAG, unfinishedTree);
  if (fs.existsSync(anchorTree)) {
    fs.rmSync(unfinishedTree, { recursive: true, force: true });
    return anchorTree;
  }
  fs.renameSync(unfinishedTree, anchorTree);
  return anchorTree;
}

function directoryBeforeLoop(skill: string): string | null {
  const candidates = [anchorTreeDirectory(), path.join(attemptDirectory(`${skill}-1`), "base")];
  return candidates.find((directory) => fs.existsSync(path.join(directory, SKILLS_PATH, skill, "SKILL.md"))) ?? null;
}

async function anchorRuns(skill: string, baseSkills: string, frozenHash: string): Promise<CaseRuns[] | null> {
  const anchorTree = directoryBeforeLoop(skill);
  if (!anchorTree) return null;
  const anchorSkills = path.join(anchorTree, SKILLS_PATH);
  const anchorHash = contentHash(anchorSkills, [skill]);
  if (anchorHash === contentHash(baseSkills, [skill])) return null;
  const runsPath = path.join(stateDirectory(), "anchors", `${skill}.json`);
  const key = `${anchorHash}:${frozenHash}:${measurementSetup}`;
  let anchor = readStoredRuns<{ anchor: MeasuredCase[] }>(runsPath, key)?.anchor ?? [];
  const version: Version = { baseDirectory: anchorTree, skillsDirectory: anchorSkills };
  for (let targetRuns = RUNS_PER_ROUND; targetRuns <= FULL_RUNS; targetRuns += RUNS_PER_ROUND) {
    const round = await measureUpTo(targetRuns, anchor, version, skill, "heldout");
    anchor = round.cases;
    storeRuns(runsPath, key, { anchor });
    assertMeasured([round], skill);
  }
  return anchor;
}

function readStoredRuns<Stored>(runsPath: string, key: string): Stored | null {
  if (!fs.existsSync(runsPath)) return null;
  const stored = JSON.parse(fs.readFileSync(runsPath, "utf8")) as Stored & { key: string };
  return stored.key === key ? stored : null;
}

function storeRuns(runsPath: string, key: string, runs: object): void {
  fs.mkdirSync(path.dirname(runsPath), { recursive: true });
  fs.writeFileSync(runsPath, JSON.stringify({ key, ...runs }));
}

type Measured = { current: MeasuredCase[]; candidate: MeasuredCase[] };

async function measureBoth(targetRuns: number, measured: Measured, versions: { current: Version; candidate: Version }, skill: string, caseSet: CaseSet): Promise<{ current: Round; candidate: Round }> {
  const roundOf = (label: "current" | "candidate"): Promise<Round> => measureUpTo(targetRuns, measured[label], versions[label], skill, caseSet);
  const [current, candidate] = await Promise.all([roundOf("current"), roundOf("candidate")]);
  return { current, candidate };
}

const ratioText = (interval: Interval): string => `${interval.point.toFixed(2)} [${interval.low.toFixed(2)}, ${interval.high.toFixed(2)}]`;

function figuresOf(measured: Measured, verdict: Verdict, bytes: { current: number; candidate: number }): Record<string, string> {
  const pair = (measure: keyof Run, digits: number): string => `${averageOf(measured.current, measure).toFixed(digits)} -> ${averageOf(measured.candidate, measure).toFixed(digits)}`;
  return {
    quality: `${pair("score", 3)}, change ${ratioText(verdict.qualityDelta)}`,
    tokens: `${pair("tokens", 0)}, ratio ${ratioText(verdict.tokenRatio)}`,
    seconds: `${pair("seconds", 0)}, ratio ${ratioText(verdict.secondsRatio)}`,
    bytes: `${bytes.current} -> ${bytes.candidate}`,
    runs: `${fewestRuns(measured.candidate)} per case, ${measured.candidate.length} cases`,
  };
}

function qualityByCase({ current, candidate }: Measured): Record<string, string> {
  const averageScore = (cases: MeasuredCase[], caseName: string): string => average((cases.find((entry) => entry.caseName === caseName)?.runs ?? []).map((run) => run.score)).toFixed(2);
  return Object.fromEntries(candidate.map(({ caseName }) => [caseName, `${averageScore(current, caseName)} -> ${averageScore(candidate, caseName)}`]));
}

async function compare(attemptName: string, caseSet: CaseSet, requestedSkill: string | undefined): Promise<void> {
  const attempt = readAttempt(attemptName);
  const skill = requestedSkill ?? attempt.skill;
  const frozenHash = assertFrozen(skill);
  const touched = touchedSkills(attempt.baseSkills, attempt.candidateSkills);
  if (touched.length === 0) throw new Error("the candidate is identical to the current version, so there is nothing to keep");
  assertNothingCopied(attemptName, touched, textsUnder(attempt.baseDirectory), touched.flatMap((name) => textsUnder(path.join(attempt.candidateSkills, name))));
  assertHouseRules(attempt);
  const candidateHash = contentHash(attempt.candidateSkills, touched);
  const versions = {
    current: { baseDirectory: attempt.baseDirectory, skillsDirectory: attempt.baseSkills },
    candidate: { baseDirectory: attempt.baseDirectory, skillsDirectory: attempt.candidateSkills },
  } as const;
  const bytes = { current: markdownBytes(attempt.baseSkills, touched), candidate: markdownBytes(attempt.candidateSkills, touched) };
  const runsPath = path.join(attempt.directory, "runs", `${caseSet}-${skill}.json`);
  const key = `${contentHash(attempt.baseSkills, touched)}:${candidateHash}:${frozenHash}:${measurementSetup}`;
  let measured: Measured = readStoredRuns<Measured>(runsPath, key) ?? { current: [], candidate: [] };
  let verdict: Verdict | null = null;
  const judge = (anchor: CaseRuns[] | null): Verdict => judgeCandidate({ ...measured, anchor, currentBytes: bytes.current, candidateBytes: bytes.candidate, isIdentical: false, fullRuns: FULL_RUNS });
  const mostRuns = caseSet === "heldout" ? FULL_RUNS : RUNS_PER_ROUND;
  for (let targetRuns = RUNS_PER_ROUND; targetRuns <= mostRuns; targetRuns += RUNS_PER_ROUND) {
    const round = await measureBoth(targetRuns, measured, versions, skill, caseSet);
    measured = { current: round.current.cases, candidate: round.candidate.cases };
    storeRuns(runsPath, key, measured);
    assertMeasured([round.current, round.candidate], skill);
    verdict = judge(null);
    if (verdict.verdict !== "extend") break;
  }
  if (!verdict) throw new Error("no round was measured");
  if (caseSet === "heldout" && verdict.verdict === "keep") verdict = judge(await anchorRuns(skill, attempt.baseSkills, frozenHash));
  const figures = figuresOf(measured, verdict, bytes);
  appendLedger({ kind: "comparison", attempt: attemptName, skill, caseSet, contentHash: candidateHash, verdict: verdict.verdict, reasons: verdict.reasons, figures, qualityByCase: qualityByCase(measured) });
  console.log(`${caseSet} cases of ${skill}, current -> candidate`);
  for (const [name, figure] of Object.entries(figures)) console.log(`${name}: ${figure}`);
  if (caseSet === "tuning") printCases(measured.candidate);
  console.log(`VERDICT ${verdict.verdict}: ${verdict.reasons.join("; ")}`);
}

async function main(): Promise<void> {
  const { positionals: [command = "", target = ""], values } = parseArgs({ allowPositionals: true, options: { set: { type: "string", default: "tuning" }, skill: { type: "string" } } });
  if (values.set !== "tuning" && values.set !== "heldout") throw new Error("--set takes tuning or heldout");
  const caseSet = values.set;
  const commands: Record<string, () => void | Promise<void>> = {
    baseline: () => baseline(target),
    freeze: () => freeze(target),
    compare: () => compare(target, caseSet, values.skill),
  };
  const run = commands[command];
  if (!run || !target) throw new Error("usage: measure.ts baseline <skill> | freeze <skill> | compare <attempt> --set tuning|heldout [--skill <name>]");
  await run();
}

try {
  await main();
} catch (error) {
  console.error((error as Error).message);
  process.exitCode = 1;
}
