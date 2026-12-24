import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import type { Run } from "./keep-rule.ts";
import { MEASURED_MODEL } from "./ledger.ts";

const JUDGE_MODEL = "claude-sonnet-5-6";
const EFFORT = "medium";
const FEWEST_FREE_BYTES = Number(process.env.SKILL_LOOP_FEWEST_FREE_BYTES ?? 1.5e9);
const MEMORY_CHECK_INTERVAL_MS = 15_000;
const MEMORY_DEADLINE_MS = 60 * 60 * 1000;
const EVAL_DEADLINE_MS = 3 * 60 * 60 * 1000;

export type MeasuredRun = Run & { failures: string[] };
export type MeasuredCase = { caseName: string; runs: MeasuredRun[] };
export type Round = { cases: MeasuredCase[]; unmeasured: string[] };
type EvalRun = { score: number; durationSeconds: number; error: string | null; tracePath: string; skippedPaidGraders?: boolean; graders: { name: string; passed: boolean; explanation?: string }[] };
export type EvalReport = { cases: { name: string; arms: { with: EvalRun[] } }[]; errorText: string };

const claudeBinary = fs.realpathSync(execFileSync("which", ["claude"], { encoding: "utf8" }).trim());
export const RUNNER_SETUP = [MEASURED_MODEL, JUDGE_MODEL, EFFORT, path.basename(claudeBinary), process.version];

const unfinishedWork = new Set<() => void>();
for (const [signal, exitCode] of [["SIGINT", 130], ["SIGTERM", 143]] as const) {
  process.once(signal, () => {
    for (const abandon of unfinishedWork) abandon();
    process.exit(exitCode);
  });
}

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

function pathOfFoldersTheEvalSandboxShows(): string {
  const folders = (process.env.PATH ?? "").split(path.delimiter);
  const nodeFolder = path.dirname(process.execPath);
  const folderAboveNpmLibrary = path.dirname(nodeFolder);
  return [...[nodeFolder, folderAboveNpmLibrary].filter((folder) => !folders.includes(folder)), ...folders].join(path.delimiter);
}

function runPluginEval(runDirectory: string, runs: number): Promise<EvalReport> {
  const reportPath = path.join(runDirectory, "o.json");
  const child = spawn(claudeBinary, [
    "plugin", "eval", path.join(runDirectory, "b"), "--ablation", "none", "--runs", String(runs), "-j", String(runsAtOnce()),
    "--model", MEASURED_MODEL, "--judge-model", JUDGE_MODEL, "--threshold", "0", "--trust-plugin", "--scaffold", "--keep-temp", "--no-publish",
    "--output-dir", path.join(runDirectory, "o"), "--json", reportPath, "--allow-tools", "Bash", "Write", "Edit",
  ], { env: { ...process.env, PATH: pathOfFoldersTheEvalSandboxShows(), TMPDIR: path.join(runDirectory, "t"), CLAUDE_CODE_EFFORT_LEVEL: EFFORT, DISABLE_AUTOUPDATER: "1" }, stdio: ["ignore", "ignore", "pipe"], timeout: EVAL_DEADLINE_MS });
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

type FaultFinder = (tracePath: string) => string | null;

function measuredRun(run: EvalRun, faultOf: FaultFinder): MeasuredRun | string {
  if (run.graders.length === 0 || run.error === "interrupted") return run.error ?? "no grader ran";
  const brokenGrader = run.graders.find((grader) => grader.explanation?.startsWith("grader threw"));
  if (brokenGrader?.explanation) return brokenGrader.explanation;
  if (run.skippedPaidGraders) return "the judge was skipped";
  const checkerFault = run.error === null ? faultOf(run.tracePath) : null;
  if (checkerFault) return checkerFault;
  const tokens = tokensInTrace(run.tracePath);
  if (tokens === 0) return `its trace holds no token count (${run.error ?? "no error reported"})`;
  const failures = run.graders.filter((grader) => !grader.passed).map((grader) => `${grader.name}: ${grader.explanation ?? "failed"}`);
  return { score: run.score, tokens, seconds: run.durationSeconds, failures: run.error ? [run.error, ...failures] : failures };
}

export function readRound(report: EvalReport, caseNames: string[], requestedRuns: number, faultOf: FaultFinder = () => null): Round {
  const round: Round = { cases: [], unmeasured: [] };
  for (const caseName of caseNames) {
    const reportedRuns = report.cases.find((entry) => entry.name === caseName)?.arms.with ?? [];
    const outcomes = reportedRuns.map((run) => measuredRun(run, faultOf));
    const problems = outcomes.filter((outcome) => typeof outcome === "string");
    round.cases.push({ caseName, runs: outcomes.filter((outcome) => typeof outcome !== "string") });
    round.unmeasured.push(...problems.map((problem) => `${caseName}: ${problem}`));
    if (reportedRuns.length < requestedRuns) round.unmeasured.push(`${caseName}: the runner reported ${reportedRuns.length} of ${requestedRuns} runs: ${report.errorText.slice(-500)}`);
  }
  return round;
}

export function keepTraces(report: EvalReport, destination: string, caseNames: string[]): void {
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

export async function withEvalReport<Outcome>(runs: number, writeBundle: (bundleDirectory: string) => void, read: (report: EvalReport, bundleDirectory: string) => Outcome): Promise<Outcome> {
  await waitForMemory();
  const cacheRoot = path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache"), "skill-evals");
  fs.mkdirSync(cacheRoot, { recursive: true });
  removeAbandonedRuns(cacheRoot);
  const runDirectory = fs.mkdtempSync(path.join(cacheRoot, "r"));
  const cleanUp = (): void => removeRunDirectory(runDirectory);
  unfinishedWork.add(cleanUp);
  try {
    fs.mkdirSync(path.join(runDirectory, "t"));
    const bundleDirectory = path.join(runDirectory, "b");
    writeBundle(bundleDirectory);
    return read(await runPluginEval(runDirectory, runs), bundleDirectory);
  } finally {
    cleanUp();
    unfinishedWork.delete(cleanUp);
  }
}
