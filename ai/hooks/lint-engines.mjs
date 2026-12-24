import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { isPathOwned } from "./repo-ownership.mjs";
import { hasGeneratedHeader, isSizeExemptPath, isTestPath, lineCountOf } from "./size-scanner.mjs";
import { biomeCmd, npmGlobalRoots, pythonBin, pythonToolCommand } from "./validate-file.mjs";

const RULE_DIRECTORY = path.join(import.meta.dirname, "..", "lint");
const PROCESS_TREE_RUNNER = path.join(import.meta.dirname, "run-process-tree.mjs");
const TYPE_CHECKER_MEMORY_LIMIT = "1GiB";
const MAX_ENGINE_OUTPUT_BYTES = 512 * 1024 * 1024;
const COMPONENT_EXTENSIONS = new Set([".astro", ".vue", ".svelte"]);
const SCRIPT_EXTENSIONS = new Set([".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ...COMPONENT_EXTENSIONS]);
const TEMPLATE_BLIND_RULE_PATTERN = /\/(?:noUnusedVariables|noUnusedImports|useConst|useImportType)$/;
const PYTHON_EXTENSIONS = new Set([".py"]);
const RECURSION_RULE = "house(no-recursion)";
const FUNCTION_SIZE_RULES = new Set(["eslint(max-lines-per-function)", "PLR0915"]);
const MIN_OVERSIZED_FUNCTION_LINES = 51;
const EDIT_TIMEOUT_MS = 3000;
export const UNPARSED_RULE = "invalid-syntax";
const BIOME_CONFIG_NAMES = ["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];
const RUFF_CONFIG_NAMES = ["ruff.toml", ".ruff.toml"];

const LINTER_CONFIG_NAMES = new Set([...BIOME_CONFIG_NAMES, ...RUFF_CONFIG_NAMES, "pyproject.toml", "ty.toml"]);
const TYPE_CONFIG_PATTERN = /^[jt]sconfig.*\.json$/;
const REJECTED_TYPE_CONFIG_RULE = "typescript(tsconfig-error)";

export function isLinterConfigPath(filePath) {
  return LINTER_CONFIG_NAMES.has(path.basename(filePath));
}

export function isTypeConfigPath(filePath) {
  return TYPE_CONFIG_PATTERN.test(path.basename(filePath));
}

export function ruleSetIn(directory) {
  const { limitRules, generalRules, limits } = JSON.parse(fs.readFileSync(path.join(directory, "ruff-rules.json"), "utf8"));
  return { oxlintConfigPath: path.join(directory, "oxlint.json"), pythonLimitRules: limitRules, pythonGeneralRules: generalRules, pythonLimits: limits };
}

function hasExtension(filePath, extensions) {
  return extensions.has(path.extname(filePath).toLowerCase());
}

export function isLintablePath(filePath) {
  return hasExtension(filePath, SCRIPT_EXTENSIONS) || hasExtension(filePath, PYTHON_EXTENSIONS);
}

function hasAnyFile(root, fileNames) {
  return fileNames.some((fileName) => fs.existsSync(path.join(root, fileName)));
}

function hasRuffConfig(root) {
  if (hasAnyFile(root, RUFF_CONFIG_NAMES)) return true;
  const projectPath = path.join(root, "pyproject.toml");
  return fs.existsSync(projectPath) && /^\[tool\.ruff\b/m.test(fs.readFileSync(projectPath, "utf8"));
}

function oxlintInstallation() {
  const globalRoots = npmGlobalRoots();
  const packageRoot = globalRoots.find((globalRoot) => fs.existsSync(path.join(globalRoot, "oxlint", "bin", "oxlint")));
  if (!packageRoot) return null;
  const typeCheckerRoot = globalRoots.find((globalRoot) => fs.existsSync(path.join(globalRoot, "oxlint-tsgolint", "bin", "tsgolint.js"))) ?? packageRoot;
  return {
    command: [process.execPath, PROCESS_TREE_RUNNER, process.execPath, path.join(packageRoot, "oxlint", "bin", "oxlint")],
    typeCheckerPath: path.join(typeCheckerRoot, "oxlint-tsgolint", "bin", "tsgolint.js"),
  };
}

function explanationLineOf(failureText) {
  const lines = failureText.trim().split("\n");
  return lines[0].startsWith("Traceback") ? lines.at(-1) : lines[0];
}

function runEngine({ engine, command, root, timeoutMs, environment = {}, findingsOf }) {
  const engineRun = spawnSync(command[0], command.slice(1), {
    cwd: root, encoding: "utf8", timeout: timeoutMs, maxBuffer: MAX_ENGINE_OUTPUT_BYTES, env: { ...process.env, ...environment },
  });
  try {
    return { findings: findingsOf(JSON.parse(engineRun.stdout)).map((finding) => ({ ...finding, engine })), unjudged: [] };
  } catch {
    const explanation = [engineRun.error?.message, engineRun.stderr, engineRun.stdout].find((text) => text?.trim()) ?? `exit ${engineRun.status}`;
    return { findings: [], unjudged: [{ engine, explanation: explanationLineOf(explanation).replaceAll(root, "").slice(0, 200) }] };
  }
}

function oxlintRun({ root, targets, isTypeAware, timeoutMs, ruleSet }) {
  const installation = oxlintInstallation();
  if (!installation) return { findings: [], unjudged: [{ engine: "Oxlint", explanation: "not installed" }] };
  const generalRules = hasAnyFile(root, BIOME_CONFIG_NAMES) ? [] : ["-D", "correctness"];
  const typeAware = isTypeAware ? ["--type-aware"] : [];
  return withRejectedTypeConfigs(root, runEngine({
    engine: "Oxlint",
    root,
    timeoutMs,
    command: [...installation.command, ...generalRules, ...typeAware, "-c", ruleSet.oxlintConfigPath, "--disable-nested-config", "--no-error-on-unmatched-pattern", "-f", "json", "--", ...targets],
    environment: { OXLINT_TSGOLINT_PATH: installation.typeCheckerPath, GOMEMLIMIT: TYPE_CHECKER_MEMORY_LIMIT },
    findingsOf: ({ diagnostics }) => diagnostics.map((diagnostic) => ({
      rule: diagnostic.code ?? UNPARSED_RULE, path: diagnostic.filename, line: diagnostic.labels[0]?.span.line ?? 1,
      message: diagnostic.code === REJECTED_TYPE_CONFIG_RULE ? `${diagnostic.message}: ${diagnostic.help}` : diagnostic.message,
    })),
  }));
}

function withRejectedTypeConfigs(root, { findings, unjudged }) {
  const rejectedConfigs = findings.filter(({ rule }) => rule === REJECTED_TYPE_CONFIG_RULE);
  return {
    findings: findings.filter(({ rule }) => rule !== REJECTED_TYPE_CONFIG_RULE),
    unjudged: [...unjudged, ...rejectedConfigs.map((rejected) => ({ engine: "Oxlint", explanation: explanationLineOf(`type-aware rules skipped, ${rejected.path}:${rejected.line} ${rejected.message.replaceAll(`${root}/`, "")}`) }))],
  };
}

function biomeRun({ root, files, timeoutMs }) {
  const command = biomeCmd();
  if (!command) return { findings: [], unjudged: [{ engine: "Biome", explanation: "not installed" }] };
  return runEngine({
    engine: "Biome",
    root,
    timeoutMs,
    command: [...command, "lint", "--reporter=json", "--max-diagnostics=none", "--no-errors-on-unmatched", "--", ...files],
    findingsOf: ({ diagnostics }) => diagnostics
      .filter(({ category, severity }) => category?.startsWith("lint/") && severity !== "info")
      .map(({ category, location, message }) => ({ rule: category, path: location.path, line: location.start?.line ?? 1, message }))
      .filter((finding) => !TEMPLATE_BLIND_RULE_PATTERN.test(finding.rule) || !hasExtension(finding.path, COMPONENT_EXTENSIONS)),
  });
}

function ruffRun({ root, files, timeoutMs, rules, ruleSet }) {
  const ruleArguments = rules === null ? ["--force-exclude"] : [
    "--isolated", "--preview", "--select", rules.join(","),
    ...Object.entries(ruleSet.pythonLimits).flatMap(([setting, limit]) => ["--config", `${setting}=${limit}`]),
  ];
  return runEngine({
    engine: "Ruff",
    root,
    timeoutMs,
    command: [...pythonToolCommand("ruff"), "check", "--no-cache", ...ruleArguments, "--output-format=json", "--", ...files],
    findingsOf: (diagnostics) => diagnostics
      .map(({ code, filename, location, message }) => ({ rule: code ?? UNPARSED_RULE, path: path.relative(root, filename), line: location.row, message }))
      .filter((finding) => !finding.rule.startsWith("ANN") || !isTestPath(finding.path)),
  });
}

function tyRun({ root, targets, timeoutMs }) {
  return runEngine({
    engine: "ty",
    root,
    timeoutMs,
    command: [...pythonToolCommand("ty"), "check", "--ignore", "import-not-found", "--output-format=gitlab", "--", ...targets],
    findingsOf: (diagnostics) => diagnostics.map((diagnostic) => ({
      rule: `ty(${diagnostic.check_name})`, path: diagnostic.location.path, line: diagnostic.location.positions.begin.line,
      message: diagnostic.description.replace(`${diagnostic.check_name}: `, ""),
    })),
  });
}

function presentPaths(root, paths) {
  return paths.filter((candidate) => fs.existsSync(path.join(root, candidate)));
}

function scriptRuns(request, files) {
  if (files.length === 0) return [];
  const presentFiles = presentPaths(request.root, files);
  const targets = presentPaths(request.root, request.targets ?? files);
  const limits = targets.length > 0 ? [oxlintRun({ ...request, targets })] : [];
  if (presentFiles.length === 0 || !hasAnyFile(request.root, BIOME_CONFIG_NAMES)) return limits;
  return [...limits, biomeRun({ ...request, files: presentFiles })];
}

function ruffRuns(request, files) {
  if (files.length === 0) return [];
  const { pythonLimitRules, pythonGeneralRules } = request.ruleSet;
  if (!hasRuffConfig(request.root)) return [ruffRun({ ...request, files, rules: [...pythonLimitRules, ...pythonGeneralRules] })];
  return [ruffRun({ ...request, files, rules: pythonLimitRules }), ruffRun({ ...request, files, rules: null })];
}

function pythonRuns(request, files) {
  if (files.length === 0) return [];
  const targets = presentPaths(request.root, request.targets ?? files);
  const types = request.isTypeAware && targets.length > 0 ? [tyRun({ ...request, targets })] : [];
  return [...ruffRuns(request, presentPaths(request.root, files)), ...types];
}

function isCountedFinding(root, { rule, path: filePath }) {
  if (!FUNCTION_SIZE_RULES.has(rule)) return true;
  return !isSizeExemptPath(filePath) && !hasGeneratedHeader(fs.readFileSync(path.join(root, filePath), "utf8"));
}

function withWeight(finding) {
  if (!FUNCTION_SIZE_RULES.has(finding.rule)) return { ...finding, weight: 1 };
  const [measured, limit] = finding.message.match(/\d+/g).slice(-2).map(Number);
  return { ...finding, weight: measured - limit };
}

function recursionRun({ root, timeoutMs }, engine, interpreter, scannerName, files) {
  if (files.length === 0) return { findings: [], unjudged: [] };
  const { findings: rows, unjudged } = runEngine({
    engine, root, timeoutMs, command: [...interpreter, path.join(import.meta.dirname, scannerName), ...files],
    findingsOf: (scannedRows) => scannedRows.map((row) => ({ ...row, rule: RECURSION_RULE })),
  });
  return {
    findings: rows.filter(({ unread }) => unread === undefined),
    unjudged: [...unjudged, ...rows.flatMap(({ unread }) => (unread === undefined ? [] : [{ engine, explanation: explanationLineOf(unread).replaceAll(root, "").slice(0, 200) }]))],
  };
}

function recursionRuns(request, files) {
  const scriptFiles = presentPaths(request.root, files.filter((filePath) => hasExtension(filePath, SCRIPT_EXTENSIONS)));
  const pythonFiles = presentPaths(request.root, files.filter((filePath) => hasExtension(filePath, PYTHON_EXTENSIONS)));
  return [
    recursionRun(request, "Recursion scan", [process.execPath], "recursion-scanner.mjs", scriptFiles),
    recursionRun(request, "Python recursion scan", [pythonBin(), "-I"], "recursion-scanner.py", pythonFiles),
  ];
}

function limitRuns(request, files) {
  return [
    ...scriptRuns(request, files.filter((filePath) => hasExtension(filePath, SCRIPT_EXTENSIONS))),
    ...pythonRuns(request, files.filter((filePath) => hasExtension(filePath, PYTHON_EXTENSIONS))),
  ];
}

function judgedRuns(root, engineRuns) {
  return { findings: engineRuns.flatMap(({ findings }) => findings).filter((finding) => isCountedFinding(root, finding)).map(withWeight), unjudged: engineRuns.flatMap(({ unjudged }) => unjudged) };
}

export function lintFindings({ root, files, targets, isTypeAware, timeoutMs, ruleSet = ruleSetIn(RULE_DIRECTORY) }) {
  const request = { root, targets, isTypeAware, timeoutMs, ruleSet };
  return judgedRuns(root, [...limitRuns(request, files), ...recursionRuns(request, files)]);
}

export function functionSizeSyntaxFor(filePath) {
  return isLintablePath(filePath) && !isSizeExemptPath(filePath) && isPathOwned(path.resolve(filePath)) ? { filePath } : null;
}

export function scanExcessFunctionLines(content, { filePath }) {
  if (lineCountOf(content) < MIN_OVERSIZED_FUNCTION_LINES) return [];
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "function-size-"));
  try {
    const fileName = path.basename(filePath);
    fs.writeFileSync(path.join(directory, fileName), content);
    const { findings, unjudged } = judgedRuns(directory, limitRuns({ root: directory, isTypeAware: false, timeoutMs: EDIT_TIMEOUT_MS, ruleSet: ruleSetIn(RULE_DIRECTORY) }, [fileName]));
    if (unjudged.length > 0) throw new Error(unjudged[0].explanation);
    if (findings.some(({ rule }) => rule === UNPARSED_RULE)) throw new Error(`${fileName} does not parse, so its functions cannot be measured`);
    return findings.filter(({ rule }) => FUNCTION_SIZE_RULES.has(rule)).flatMap(({ message, weight }) => Array(weight).fill(message));
  } finally {
    fs.rmSync(directory, { recursive: true, force: true });
  }
}
