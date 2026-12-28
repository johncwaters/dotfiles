import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";
import { secretMatches } from "../landing/lib/workspace.ts";
import { assertNothingCopied, textsUnder, versionTextPath, withoutHiddenCaseNames } from "./lib/case-text.ts";
import { keepTraces, readRound, RUNNER_SETUP, withEvalReport, type EvalReport, type MeasuredCase, type Round } from "./lib/eval-run.ts";
import { judgeCandidate, type CaseRuns, type Interval, type Run, type Verdict } from "./lib/keep-rule.ts";
import { START_TAG } from "./lib/landed.ts";
import { appendLedger, stateDirectory } from "./lib/ledger.ts";
import { addRuleHooks, assertRulesCanBeMeasured, checkerFaultOf, rulesCheckerSetup } from "./lib/rules-run.ts";
import { assertHouseRules, attemptDirectory, createBundle, EXPORTED_PATHS, exportTree, filesUnder, git, hashFiles, LINT_RULES_PATH, readAttempt, SKILLS_PATH, touchedSkills, tracesDirectory } from "./lib/skill-tree.ts";
import { isTargetIn, RULES_TARGET, targetBytes, targetHash, targetTexts, touchedTargets } from "./lib/target.ts";

const SESSION_NOTE = "Shell commands in this session have a fixed network allowlist: a call that passes allowed_domains is refused, so leave that parameter out.";
const RUNS_PER_ROUND = 3;
const FULL_RUNS = 9;
const FEWEST_CASES = { tuning: 3, heldout: 4 } as const;
const NON_PORTABLE_CHECKS: { pattern: RegExp; fault: string; portable: string }[] = [
  { pattern: /(?<![\w.~})-])\/tmp\b/, fault: "names /tmp", portable: "write under $TMPDIR" },
  { pattern: /(?<![\w.-])timeout\s+(?=[-\d$"'.{])(?![^;&|\n]*--foreground\b)/, fault: "runs timeout without --foreground", portable: "put --foreground first" },
  { pattern: /(?<![\w.-])setsid\s/, fault: "runs setsid", portable: "run it in the check's own session" },
  { pattern: /(?<![\w.-])set(?:\s+[^\s;&|]+)*?\s+(?:-[A-Za-z]*m[A-Za-z]*|-o\s+monitor)(?![\w-])/, fault: "turns on job control", portable: "leave job control off" },
];

type CaseSet = keyof typeof FEWEST_CASES;
type Version = { baseDirectory: string; treeDirectory: string };

const measurementSetup = (target: string): string => [...RUNNER_SETUP, SESSION_NOTE, ...(target === RULES_TARGET ? [rulesCheckerSetup()] : [])].join(" ");
const casesDirectory = (skill: string, caseSet?: CaseSet): string => path.join(stateDirectory(), "cases", skill, caseSet ?? "");
const caseNamesOf = (skill: string, caseSet: CaseSet): string[] => fs.readdirSync(casesDirectory(skill, caseSet)).sort();

function addCaseToBundle(caseDirectory: string, bundledCase: string): void {
  fs.cpSync(caseDirectory, bundledCase, { recursive: true });
  const promptPath = path.join(bundledCase, "prompt.md");
  const prompt = fs.readFileSync(promptPath, "utf8");
  const promptAfterOpening = prompt.startsWith("---\n") ? prompt.slice("---\n".length) : `---\n${prompt}`;
  fs.writeFileSync(promptPath, `---\nappend_system_prompt: ${JSON.stringify(SESSION_NOTE)}\n${promptAfterOpening}`);
}

function measureVersion(version: Version, target: string, caseSet: CaseSet, caseNames: string[], runs: number): Promise<Round> {
  const isRules = target === RULES_TARGET;
  return withEvalReport(runs, (bundleDirectory) => {
    createBundle(version.baseDirectory, path.join(version.treeDirectory, SKILLS_PATH), bundleDirectory);
    if (isRules) addRuleHooks(bundleDirectory, version.baseDirectory);
    for (const caseName of caseNames) addCaseToBundle(path.join(casesDirectory(target, caseSet), caseName), path.join(bundleDirectory, "evals", caseName));
  }, (report, bundleDirectory) => {
    if (caseSet === "tuning") keepTuningTraces(report, version, target);
    return readRound(report, caseNames, runs, isRules ? (tracePath) => checkerFaultOf(bundleDirectory, tracePath) : undefined);
  });
}

function keepTuningTraces(report: EvalReport, version: Version, target: string): void {
  const traceDirectory = tracesDirectory(target, targetHash(version.treeDirectory, [target]));
  keepTraces(report, traceDirectory, caseNamesOf(target, "tuning"));
  const ownSkills = touchedSkills(path.join(version.baseDirectory, SKILLS_PATH), path.join(version.treeDirectory, SKILLS_PATH));
  const ownTexts = ownSkills.flatMap((name) => textsUnder(path.join(version.treeDirectory, SKILLS_PATH, name)));
  fs.writeFileSync(versionTextPath(traceDirectory), [...EXPORTED_PATHS.flatMap((exported) => textsUnder(path.join(version.baseDirectory, exported))), ...ownTexts].join("\n"));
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
  const readsStandard = (name: string): boolean => filesUnder(path.join(directory, name, "graders")).some((file) => fs.readFileSync(file, "utf8").includes(".grading/standard.txt"));
  const ungradedByStandard = skill === RULES_TARGET ? caseDirectories.filter((name) => !readsStandard(name)) : [];
  const casesWithOwnSystemPrompt = filesUnder(directory).filter((file) => ["prompt.md", "case.yaml"].includes(path.basename(file)) && /^\s*append_system_prompt\s*:/m.test(fs.readFileSync(file, "utf8")));
  const textLines = filesUnder(directory).flatMap((file) => fs.readFileSync(file, "utf8").split("\n").map((text, index) => ({ filePath: file, lineNumber: index + 1, text })));
  const sandboxedSetupLines = skill === RULES_TARGET ? textLines.filter(({ filePath }) => path.basename(filePath) === "setup.sh") : [];
  const nonPortableLines = sandboxedSetupLines.flatMap(({ filePath, lineNumber, text }) =>
    NON_PORTABLE_CHECKS.filter(({ pattern }) => pattern.test(text)).map(({ fault, portable }) => `${caseSet}/${path.relative(directory, filePath)}:${lineNumber} ${fault}, which fails in the macOS case sandbox; ${portable}`),
  );
  return [
    ...(caseDirectories.length < FEWEST_CASES[caseSet] ? [`${caseSet} needs at least ${FEWEST_CASES[caseSet]} cases, has ${caseDirectories.length}`] : []),
    ...tellingNames.map((name) => `heldout/${name} can tell a worker what the hidden case tests; name the folder heldout-1, heldout-2, and so on, and its case.yaml the same`),
    ...caseDirectories.filter((name) => nameInYaml(name) !== name).map((name) => `${caseSet}/${name} is called ${nameInYaml(name)} in its case.yaml, and the runner reports it by that name; make it ${name}`),
    ...incomplete.map((name) => `${caseSet}/${name} lacks prompt.md or a grader`),
    ...ungradedByStandard.map((name) => `${caseSet}/${name} has no grader on .grading/standard.txt, so breaking a code rule would cost nothing`),
    ...firingGraders.map((file) => `${path.relative(directory, file)} grades whether the skill fired, which would block every retirement`),
    ...casesWithOwnSystemPrompt.map((file) => `${path.relative(directory, file)} sets append_system_prompt, which every measured case already gets from measure.ts; say it in the prompt`),
    ...secretMatches(textLines).map((match) => `holds a credential: ${match}`),
    ...nonPortableLines,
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
  const measuredFolders = ["ai", skill === RULES_TARGET ? "agent-lint" : LINT_RULES_PATH];
  const treeId = git(["ls-tree", "HEAD", ...measuredFolders], git(["rev-parse", "--show-toplevel"]));
  const directory = casesDirectory(skill, caseSet);
  const storedCases = caseNamesOf(skill, caseSet).map((caseName) => ({
    caseName, runsPath: path.join(stateDirectory(), "baselines", skill, caseSet, `${caseName}.json`),
    key: `${treeId}:${hashFiles(directory, filesUnder(path.join(directory, caseName)))}:${measurementSetup(skill)}`,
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
    const version: Version = { baseDirectory: treeDirectory, treeDirectory };
    if (skill === RULES_TARGET) assertRulesCanBeMeasured(treeDirectory);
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
  return candidates.find((directory) => isTargetIn(directory, skill)) ?? null;
}

async function anchorRuns(skill: string, baseDirectory: string, frozenHash: string): Promise<CaseRuns[] | null> {
  const anchorTree = directoryBeforeLoop(skill);
  if (!anchorTree) return null;
  const anchorHash = targetHash(anchorTree, [skill]);
  if (anchorHash === targetHash(baseDirectory, [skill])) return null;
  const runsPath = path.join(stateDirectory(), "anchors", `${skill}.json`);
  const key = `${anchorHash}:${frozenHash}:${measurementSetup(skill)}`;
  let anchor = readStoredRuns<{ anchor: MeasuredCase[] }>(runsPath, key)?.anchor ?? [];
  const version: Version = { baseDirectory: anchorTree, treeDirectory: anchorTree };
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
  const touched = touchedTargets(attempt.skill, attempt.baseDirectory, attempt.candidateDirectory);
  if (touched.length === 0) throw new Error("the candidate is identical to the current version, so there is nothing to keep");
  assertNothingCopied(attemptName, touched, textsUnder(attempt.baseDirectory), targetTexts(attempt.candidateDirectory, touched));
  const isRules = touched.includes(RULES_TARGET);
  if (isRules) assertRulesCanBeMeasured(attempt.candidateDirectory);
  assertHouseRules(attempt);
  const candidateHash = targetHash(attempt.candidateDirectory, touched);
  const versions = {
    current: { baseDirectory: attempt.baseDirectory, treeDirectory: attempt.baseDirectory },
    candidate: { baseDirectory: isRules ? attempt.candidateDirectory : attempt.baseDirectory, treeDirectory: attempt.candidateDirectory },
  } as const;
  const bytes = { current: targetBytes(attempt.baseDirectory, touched), candidate: targetBytes(attempt.candidateDirectory, touched) };
  const runsPath = path.join(attempt.directory, "runs", `${caseSet}-${skill}.json`);
  const key = `${targetHash(attempt.baseDirectory, touched)}:${candidateHash}:${frozenHash}:${measurementSetup(skill)}`;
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
  if (caseSet === "heldout" && verdict.verdict === "keep") verdict = judge(await anchorRuns(skill, attempt.baseDirectory, frozenHash));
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
