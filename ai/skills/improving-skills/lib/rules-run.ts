import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { miseDataDirectory, npmGlobalRoots, pythonBin, pythonToolCommand } from "../../../hooks/validate-file.mjs";
import { runInSandbox } from "./case-sandbox.ts";
import { filesUnder, hashFiles } from "./skill-tree.ts";
import { codeSectionsIn, rulesThatDoNotRun } from "./target.ts";

const AI_DIRECTORY = path.join(import.meta.dirname, "..", "..", "..");
const PROGRAM_DIRECTORY = path.join(AI_DIRECTORY, "..", "agent-lint");
const CHECKER_PROGRAM_SOURCES = ["Cargo.lock", "Cargo.toml", "src", "tools/python-scopes.py"];
const CHECKER_PATH = path.join(import.meta.dirname, "grade-workspace.mjs");
const STANDARD_DIRECTORY = path.join(import.meta.dirname, "..", "standard");
const CHECKER_SECONDS = 400;
const SANDBOX_TIMEOUT_MS = 10_000;
const NAMED_SCRIPT = /["']((?:\.{1,2}\/)*[\w./-]+\.(?:mjs|ts|py))["']/g;

function checkerFiles(): string[] {
  const files = new Set([CHECKER_PATH]);
  for (const file of files) {
    const namedPaths = Array.from(fs.readFileSync(file, "utf8").matchAll(NAMED_SCRIPT), ([, name = ""]) => path.join(path.dirname(file), name));
    for (const namedPath of namedPaths.filter((candidate) => fs.existsSync(candidate))) files.add(namedPath);
  }
  return [...files, ...filesUnder(STANDARD_DIRECTORY)].sort();
}

const npmRootOf = (packageName: string): string => npmGlobalRoots().find((root: string) => fs.existsSync(path.join(root, packageName))) ?? "";

function engineVersions(): string[] {
  const packages = ["oxlint", "oxlint-tsgolint"].map((name) => {
    const { version } = JSON.parse(fs.readFileSync(path.join(npmRootOf(name), name, "package.json"), "utf8")) as { version: string };
    return `${name} ${version}`;
  });
  const pythonTools = ["ruff", "ty"].map((name) => {
    const [command = "", ...toolArguments] = pythonToolCommand(name) as string[];
    return execFileSync(command, [...toolArguments, "--version"], { encoding: "utf8" }).trim();
  });
  return [...packages, ...pythonTools];
}

export const rulesCheckerSetup = (): string => [hashFiles(AI_DIRECTORY, checkerFiles()), hashFiles(PROGRAM_DIRECTORY, CHECKER_PROGRAM_SOURCES.flatMap((source) => filesUnder(path.join(PROGRAM_DIRECTORY, source)))), ...engineVersions()].join(" ");

export const codeRulesText = (tree: string): string => `Rules for the code you write in this session:\n\n${codeSectionsIn(tree)}`;

export function assertRulesCanBeMeasured(tree: string): void {
  const emptyDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "sandbox-check-"));
  const sandboxCheck = runInSandbox(emptyDirectory, ["true"], SANDBOX_TIMEOUT_MS);
  fs.rmSync(emptyDirectory, { recursive: true, force: true });
  if (sandboxCheck.status !== 0) throw new Error(`the checker runs a case's tests only inside bubblewrap, which does not work here: ${sandboxCheck.error?.message ?? sandboxCheck.stderr}`);
  const problems = rulesThatDoNotRun(tree);
  if (problems.length > 0) throw new Error(problems.join("\n"));
}

export const linterLocations = (): Record<string, string> => ({
  MISE_DATA_DIR: miseDataDirectory(),
  npm_config_prefix: path.join(npmRootOf("oxlint"), "..", ".."),
  PYTHONUSERBASE: execFileSync(pythonBin(), ["-m", "site", "--user-base"], { encoding: "utf8" }).trim(),
});

export const builtProgramPath = (programDirectory: string = PROGRAM_DIRECTORY): string => execFileSync("bash", [path.join(programDirectory, "build.sh")], { encoding: "utf8" }).trim();

const gradingDirectory = (bundleDirectory: string): string => path.join(bundleDirectory, "..", "grading");

export function addRuleHooks(bundleDirectory: string, baseDirectory: string): void {
  const locations = Object.entries(linterLocations()).map(([name, location]) => `${name}=${JSON.stringify(location)}`).join(" ");
  const hookRunning = (scriptPath: string, timeout: number, argument = ""): { hooks: object[] } => ({ hooks: [{ type: "command", command: `${locations} node ${JSON.stringify(scriptPath)} ${argument}`.trim(), timeout }] });
  const editHook = (scriptName: string): object => ({ matcher: "Write|Edit|MultiEdit", ...hookRunning(path.join(bundleDirectory, "hooks", scriptName), 30) });
  const checkerHook = hookRunning(CHECKER_PATH, CHECKER_SECONDS, `${JSON.stringify(gradingDirectory(bundleDirectory))} ${JSON.stringify(builtProgramPath())}`);
  const measuredProgram = path.join(baseDirectory, "agent-lint");
  const programHooks = fs.existsSync(measuredProgram) ? [{ matcher: "Write|Edit|MultiEdit", hooks: [{ type: "command", command: `${locations} ${JSON.stringify(builtProgramPath(measuredProgram))} hook pre-edit --agent=claude`, timeout: 5 }] }] : [];
  const hooks = { SessionStart: [checkerHook], PreToolUse: [...programHooks, editHook("edit-judge.mjs")], PostToolUse: [editHook("note-lint.mjs")], Stop: [checkerHook] };
  fs.writeFileSync(path.join(bundleDirectory, "hooks", "hooks.json"), JSON.stringify({ hooks }));
}

export function checkerFaultOf(bundleDirectory: string, tracePath: string): string | null {
  const sessionId = fs.readFileSync(tracePath, "utf8").match(/"session_id":"([\w-]+)"/)?.[1];
  const sessionDirectory = path.join(gradingDirectory(bundleDirectory), sessionId ?? "");
  if (!sessionId || !fs.existsSync(sessionDirectory)) return "the checker never saw this run start";
  const faultPath = path.join(sessionDirectory, "fault.txt");
  return fs.existsSync(faultPath) ? fs.readFileSync(faultPath, "utf8") : null;
}
