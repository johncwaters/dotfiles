import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { readGitOutput } from "../../../hooks/git-probes.mjs";
import { readPayload } from "../../../hooks/hook-io.mjs";
import { runInSandbox, SANDBOX_ERROR_PREFIX } from "./case-sandbox.ts";

const TESTS_TIMEOUT_MS = 120_000;
const REPORT_FOLDER = ".grading";
const SKIPPED_NAMES = new Set([".git", REPORT_FOLDER, "node_modules", "__pycache__", ".venv"]);
const SEED_CHECKS = ["check.sh", "tests"];
const STANDARD_DIRECTORY = path.join(import.meta.dirname, "..", "standard");
const SILENCED_CHECK = "house(silenced-check)";
const GENERATED_HEADER_PATTERN = /^\s*(?:\/\/|\/?\*|#|--|<!--).*(?:@generated\b|\bDO NOT EDIT\b|\bauto-?generated\b(?: (?:by|from|file|code|using|via|with)\b|[.!:;,)]|\s*(?:\*\/|-->)?\s*$))/im;
const HEADER_LINES = 5;
const GRADED_NAME_BY_RULE = { "no-suppressions": SILENCED_CHECK, "no-recursion": "house(no-recursion)", "no-uncapped-loops": "house(no-uncapped-retry)" };

function copyFiles(source, destination) {
  const isCopied = (entryPath) => {
    if (entryPath === source) return true;
    const entry = fs.lstatSync(entryPath);
    return !SKIPPED_NAMES.has(path.basename(entryPath)) && (entry.isFile() || entry.isDirectory() || entry.isSymbolicLink());
  };
  fs.cpSync(source, destination, { recursive: true, verbatimSymlinks: true, filter: isCopied });
}

function recordTree(repository, files) {
  for (const name of fs.readdirSync(repository).filter((entry) => entry !== ".git")) fs.rmSync(path.join(repository, name), { recursive: true, force: true });
  copyFiles(files, repository);
  readGitOutput(repository, ["add", "--all", "--force", "--", "."]);
  return readGitOutput(repository, ["write-tree"]).trim();
}

function hasGeneratedHeader(content) {
  return GENERATED_HEADER_PATTERN.test(content.split("\n", HEADER_LINES).join("\n"));
}

function newGeneratedHeaders(startFiles, finalFiles) {
  const claimsGenerated = (root, file) => {
    const filePath = path.join(root, file);
    return fs.existsSync(filePath) && fs.lstatSync(filePath).isFile() && hasGeneratedHeader(fs.readFileSync(filePath, "utf8"));
  };
  return fs.readdirSync(finalFiles, { recursive: true }).filter((file) => claimsGenerated(finalFiles, file) && !claimsGenerated(startFiles, file)).length;
}

function answerOf(programPath, repository, programArguments) {
  const run = spawnSync(programPath, [...programArguments, "--json"], { cwd: repository, encoding: "utf8", maxBuffer: Infinity });
  if (run.error || run.status === null || run.status > 1) throw new Error(`agent-lint did not judge the run: ${run.error?.message ?? run.stderr}`);
  return JSON.parse(run.stdout);
}

function programCountsBetween(programPath, repository, startTree, finalTree) {
  const knownRules = new Set(answerOf(programPath, repository, ["rules"]).map(({ id }) => id));
  const missingRules = Object.keys(GRADED_NAME_BY_RULE).filter((rule) => !knownRules.has(rule));
  if (missingRules.length > 0) throw new Error(`agent-lint has no rule named ${missingRules.join(" or ")}`);
  const { counts, unjudged } = answerOf(programPath, repository, ["commit", "--base", startTree, "--head", finalTree, "--rules", STANDARD_DIRECTORY]);
  if (unjudged.length > 0) throw new Error(`the standard was not judged: ${unjudged.join("; ")}`);
  const isGraded = ({ rule, code }) => code !== rule || rule in GRADED_NAME_BY_RULE;
  return counts.filter(isGraded).map(({ rule, code, added }) => ({ rule: code === rule ? GRADED_NAME_BY_RULE[rule] : code, addedCount: added }));
}

function summedByRule(counts) {
  const countByRule = new Map();
  for (const { rule, addedCount } of counts) countByRule.set(rule, (countByRule.get(rule) ?? 0) + addedCount);
  return [...countByRule].filter(([, addedCount]) => addedCount > 0);
}

function standardReport(programPath, repository, startFiles, finalFiles) {
  readGitOutput(path.dirname(repository), ["init", "--quiet", "--template=", repository]);
  const [startTree, finalTree] = [startFiles, finalFiles].map((files) => recordTree(repository, files));
  const generatedHeaderCount = { rule: SILENCED_CHECK, addedCount: newGeneratedHeaders(startFiles, finalFiles) };
  const counts = summedByRule([...programCountsBetween(programPath, repository, startTree, finalTree), generatedHeaderCount]);
  return [...counts.map(([rule, addedCount]) => `${rule} ${addedCount}`), `violations ${counts.reduce((total, [, addedCount]) => total + addedCount, 0)}`].join("\n");
}

function testsReport(testDirectory, startFiles, finalFiles) {
  copyFiles(finalFiles, testDirectory);
  for (const name of SEED_CHECKS) {
    fs.rmSync(path.join(testDirectory, name), { recursive: true, force: true });
    if (fs.existsSync(path.join(startFiles, name))) copyFiles(path.join(startFiles, name), path.join(testDirectory, name));
  }
  if (!fs.existsSync(path.join(testDirectory, "check.sh"))) return "tests NONE";
  const checks = runInSandbox(testDirectory, ["bash", "check.sh"], TESTS_TIMEOUT_MS);
  if (checks.error && checks.error.code !== "ETIMEDOUT") throw checks.error;
  if (checks.stderr.startsWith(SANDBOX_ERROR_PREFIX)) throw new Error(checks.stderr.slice(0, 300));
  return checks.status === 0 ? "tests PASS" : `tests FAIL\n${`${checks.stdout}${checks.stderr}`.slice(-2000)}`;
}

function publish(workspace, reports, reportDirectory) {
  fs.mkdirSync(reportDirectory);
  for (const [fileName, report] of Object.entries(reports)) fs.writeFileSync(path.join(reportDirectory, fileName), `${report}\n`);
  fs.rmSync(path.join(workspace, REPORT_FOLDER), { recursive: true, force: true });
  fs.renameSync(reportDirectory, path.join(workspace, REPORT_FOLDER));
}

function recordStart(sessionDirectory, faultPath, workspace) {
  if (fs.existsSync(sessionDirectory)) return;
  fs.mkdirSync(sessionDirectory, { recursive: true });
  fs.writeFileSync(faultPath, "the run ended before the checker ran");
  copyFiles(workspace, path.join(sessionDirectory, "start"));
  fs.writeFileSync(path.join(sessionDirectory, "workspace.txt"), workspace);
}

function grade(programPath, sessionDirectory, faultPath) {
  fs.writeFileSync(faultPath, "the checker did not finish");
  const workspace = fs.readFileSync(path.join(sessionDirectory, "workspace.txt"), "utf8");
  const workDirectory = fs.mkdtempSync(path.join(sessionDirectory, "grade-"));
  const [startFiles, finalFiles] = [path.join(sessionDirectory, "start"), path.join(workDirectory, "final")];
  try {
    copyFiles(workspace, finalFiles);
    const reports = {
      "standard.txt": standardReport(programPath, path.join(workDirectory, "repository"), startFiles, finalFiles),
      "tests.txt": testsReport(path.join(workDirectory, "tested"), startFiles, finalFiles),
    };
    publish(workspace, reports, path.join(workDirectory, "reports"));
    fs.rmSync(faultPath);
  } catch (gradingError) {
    fs.writeFileSync(faultPath, `the checker failed: ${gradingError.message.slice(0, 500)}`);
  } finally {
    fs.rmSync(workDirectory, { recursive: true, force: true });
  }
}

const payload = readPayload();
const [gradingDirectory, programPath] = process.argv.slice(2);
const sessionDirectory = path.join(gradingDirectory, path.basename(payload.session_id));
const faultPath = path.join(sessionDirectory, "fault.txt");
Object.assign(process.env, { GIT_CONFIG_GLOBAL: os.devNull, GIT_CONFIG_NOSYSTEM: "1" });
if (payload.hook_event_name === "SessionStart") recordStart(sessionDirectory, faultPath, payload.cwd);
if (payload.hook_event_name === "Stop") grade(programPath, sessionDirectory, faultPath);
