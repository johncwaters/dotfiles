import fs from "node:fs";
import path from "node:path";
import { runEngine, STOPPABLE_TREE_COMMAND, UnjudgedOutput } from "./engine-process.mjs";
import { isTestPath } from "./size-scanner.mjs";

const ENGINE = "Clippy";
const TEST_EXEMPT_LINT = "clippy::unwrap_used";
const UNKNOWN_LINT = "unknown_lints";
const JUDGED_BY_CLIPPY = "# env-dep:CLIPPY_CONF_DIR=";
const DEPENDENCY_SOURCE_RE = /^(.+\.rs):$/gm;
const OFFLINE_ENVIRONMENT = { CARGO_NET_OFFLINE: "true", RUSTUP_AUTO_INSTALL: "0" };

export function crateFolderOf(root, filePath) {
  const folderNames = path.dirname(filePath).split(path.sep).filter((folderName) => folderName !== ".");
  const folders = ["", ...folderNames.map((_folderName, index) => path.join(...folderNames.slice(0, index + 1)))];
  return folders.findLast((folder) => fs.existsSync(path.join(root, folder, "Cargo.toml"))) ?? null;
}

function crateFoldersIn({ root, comparedRoots = [root] }, files) {
  const crateFolders = new Set(comparedRoots.flatMap((comparedRoot) => files.map((filePath) => crateFolderOf(comparedRoot, filePath))));
  return [...crateFolders].filter((crateFolder) => crateFolder !== null && fs.existsSync(path.join(root, crateFolder, "Cargo.toml"))).map((crateFolder) => path.join(root, crateFolder));
}

function describeCrate(request, crateFolder) {
  return runEngine({
    engine: ENGINE, root: request.root, workingDirectory: crateFolder, timeoutMs: request.timeoutMs, environment: OFFLINE_ENVIRONMENT,
    command: ["cargo", "metadata", "--offline", "--no-deps", "--format-version=1"],
    findingsOf: ({ packages, workspace_root: workspaceRoot }) => packages
      .filter(({ manifest_path: manifestPath }) => manifestPath === path.join(crateFolder, "Cargo.toml"))
      .map(({ name }) => ({ name, workspaceRoot })),
  });
}

function compilerMessagesIn(output) {
  const rows = output.split("\n").filter((line) => line.startsWith("{")).map((line) => JSON.parse(line));
  const messages = rows.filter(({ reason }) => reason === "compiler-message").map(({ message }) => message);
  const buildEnd = rows.find(({ reason }) => reason === "build-finished");
  const unknownLint = messages.find(({ code }) => code?.code === UNKNOWN_LINT);
  if (unknownLint) throw new UnjudgedOutput(`this toolchain is too old, ${unknownLint.message}`);
  if (buildEnd?.success) return messages;
  const compileError = messages.find(({ level, spans }) => level === "error" && spans.length > 0);
  throw new UnjudgedOutput(compileError ? `does not compile, ${compileError.spans[0].file_name}:${compileError.spans[0].line_start} ${compileError.message}` : "");
}

function findingsInWorkspace({ root }, { workspaceRoot, lints }, messages) {
  const findings = messages.filter(({ code, spans }) => lints.includes(code?.code) && spans.length > 0).map(({ code, message, spans }) => {
    const { file_name: fileName, line_start: line, column_start: column } = spans.find(({ is_primary: isPrimary }) => isPrimary) ?? spans[0];
    return { rule: code.code, path: path.relative(root, path.resolve(workspaceRoot, fileName)), line, column, message };
  });
  const findingByPlace = new Map(findings.map((finding) => [Object.values(finding).join("\0"), finding]));
  return [...findingByPlace.values()]
    .filter((finding) => !finding.path.startsWith("..") && !(finding.rule === TEST_EXEMPT_LINT && isTestPath(finding.path)))
    .map(({ column: _column, ...finding }) => finding);
}

function judgedSourcesIn(root, { workspaceRoot, buildDirectory }) {
  if (!fs.existsSync(buildDirectory)) return [];
  return fs.readdirSync(buildDirectory, { recursive: true }).filter((entry) => entry.endsWith(".d"))
    .map((entry) => fs.readFileSync(path.join(buildDirectory, entry), "utf8")).filter((dependencies) => dependencies.includes(JUDGED_BY_CLIPPY))
    .flatMap((dependencies) => [...dependencies.matchAll(DEPENDENCY_SOURCE_RE)])
    .map(([, sourcePath]) => path.relative(root, path.resolve(workspaceRoot, sourcePath.replaceAll("\\ ", " "))));
}

function workspaceRun(request, lints, { workspaceRoot, buildDirectory, crateNames }) {
  return runEngine({
    engine: ENGINE, root: request.root, workingDirectory: workspaceRoot, timeoutMs: request.timeoutMs,
    environment: { ...OFFLINE_ENVIRONMENT, CLIPPY_CONF_DIR: request.ruleSet.directory, CARGO_TARGET_DIR: buildDirectory },
    command: [
      ...STOPPABLE_TREE_COMMAND, "cargo", "clippy", "--offline", "--quiet", "--no-deps", "--all-targets", "--keep-going", "--message-format=json",
      ...crateNames.flatMap((crateName) => ["-p", crateName]), "--", "--cap-lints", "warn", ...lints.flatMap((lint) => ["--force-warn", lint]),
    ],
    readOutput: compilerMessagesIn,
    findingsOf: (messages) => findingsInWorkspace(request, { workspaceRoot, lints }, messages),
  });
}

function unjudgedFiles({ root }, files, workspaces) {
  const judgedSources = new Set(workspaces.flatMap((workspace) => judgedSourcesIn(root, workspace)));
  return files.filter((filePath) => fs.existsSync(path.join(root, filePath)) && !judgedSources.has(filePath))
    .map((filePath) => ({ engine: ENGINE, explanation: `Clippy never read ${filePath}: it is outside the default build, or the Cargo config switches Clippy off` }));
}

export function clippyRuns(request, files) {
  if (files.length === 0) return [];
  const rulesPath = path.join(request.ruleSet.directory, "rust-rules.json");
  if (!fs.existsSync(rulesPath)) return [{ findings: [], unjudged: [{ engine: ENGINE, explanation: "this rule set leaves Rust out, since judging it runs the crate's build scripts" }] }];
  const { lints } = JSON.parse(fs.readFileSync(rulesPath, "utf8"));
  const described = crateFoldersIn(request, files).map((crateFolder) => describeCrate(request, crateFolder));
  const cratesByWorkspace = Map.groupBy(described.flatMap(({ findings }) => findings), ({ workspaceRoot }) => workspaceRoot);
  const workspaces = [...cratesByWorkspace].map(([workspaceRoot, crates], index) => ({
    workspaceRoot, crateNames: crates.map(({ name }) => name), buildDirectory: path.join(request.buildDirectory, `workspace-${index}`),
  }));
  const engineRuns = workspaces.map((workspace) => workspaceRun(request, lints, workspace));
  const failures = [...described, ...engineRuns].flatMap(({ unjudged }) => unjudged);
  return [{ findings: engineRuns.flatMap(({ findings }) => findings), unjudged: failures.length > 0 ? failures : unjudgedFiles(request, files, workspaces) }];
}
