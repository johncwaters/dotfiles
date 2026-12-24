import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { grownRules } from "../../../hooks/diff-growth.mjs";
import { readGitOutput } from "../../../hooks/git-probes.mjs";
import { readPayload } from "../../../hooks/hook-io.mjs";
import { ruleSetIn } from "../../../hooks/lint-engines.mjs";
import { lintGrowth } from "../../../hooks/lint-growth.mjs";
import { hasGeneratedHeader } from "../../../hooks/size-scanner.mjs";
import { runInSandbox } from "./case-sandbox.ts";

const TESTS_TIMEOUT_MS = 120_000;
const REPORT_FOLDER = ".grading";
const SKIPPED_NAMES = new Set([".git", REPORT_FOLDER, "node_modules", "__pycache__", ".venv"]);
const SEED_CHECKS = ["check.sh", "tests"];
const STANDARD_DIRECTORY = path.join(import.meta.dirname, "..", "standard");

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

function newGeneratedHeaders(startFiles, finalFiles) {
  const claimsGenerated = (root, file) => {
    const filePath = path.join(root, file);
    return fs.existsSync(filePath) && fs.lstatSync(filePath).isFile() && hasGeneratedHeader(fs.readFileSync(filePath, "utf8"));
  };
  return fs.readdirSync(finalFiles, { recursive: true }).filter((file) => claimsGenerated(finalFiles, file) && !claimsGenerated(startFiles, file)).length;
}

function standardReport(repository, startFiles, finalFiles) {
  readGitOutput(path.dirname(repository), ["init", "--quiet", "--template=", repository]);
  const [startTree, finalTree] = [startFiles, finalFiles].map((files) => recordTree(repository, files));
  const { netNew, unjudged } = lintGrowth(repository, startTree, finalTree, ruleSetIn(STANDARD_DIRECTORY));
  if (unjudged.length > 0) throw new Error(`the standard was not judged: ${unjudged.join("; ")}`);
  const addedSuppressions = grownRules(repository, startTree, finalTree).find(({ name }) => name === "suppressions")?.added ?? 0;
  const silencedCount = addedSuppressions + newGeneratedHeaders(startFiles, finalFiles);
  const counts = [...netNew, ...(silencedCount > 0 ? [{ rule: "house(silenced-check)", addedCount: silencedCount }] : [])];
  return [...counts.map(({ rule, addedCount }) => `${rule} ${addedCount}`), `violations ${counts.reduce((total, { addedCount }) => total + addedCount, 0)}`].join("\n");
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
  if (checks.stderr.startsWith("bwrap: ")) throw new Error(checks.stderr.slice(0, 300));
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

function grade(sessionDirectory, faultPath) {
  fs.writeFileSync(faultPath, "the checker did not finish");
  const workspace = fs.readFileSync(path.join(sessionDirectory, "workspace.txt"), "utf8");
  const workDirectory = fs.mkdtempSync(path.join(sessionDirectory, "grade-"));
  const [startFiles, finalFiles] = [path.join(sessionDirectory, "start"), path.join(workDirectory, "final")];
  try {
    copyFiles(workspace, finalFiles);
    const reports = {
      "standard.txt": standardReport(path.join(workDirectory, "repository"), startFiles, finalFiles),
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
const sessionDirectory = path.join(process.argv[2], path.basename(payload.session_id));
const faultPath = path.join(sessionDirectory, "fault.txt");
Object.assign(process.env, { GIT_CONFIG_GLOBAL: os.devNull, GIT_CONFIG_NOSYSTEM: "1" });
if (payload.hook_event_name === "SessionStart") recordStart(sessionDirectory, faultPath, payload.cwd);
if (payload.hook_event_name === "Stop") grade(sessionDirectory, faultPath);
