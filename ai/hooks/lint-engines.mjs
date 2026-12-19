import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { biomeCmd, npmGlobalRoots, pythonToolCommand } from "./validate-file.mjs";

const OXLINT_CONFIG_PATH = path.join(import.meta.dirname, "..", "lint", "oxlint.json");
const TYPE_CHECKER_MEMORY_LIMIT = "1GiB";
const MAX_ENGINE_OUTPUT_BYTES = 512 * 1024 * 1024;
const COMPONENT_EXTENSIONS = new Set([".astro", ".vue", ".svelte"]);
const SCRIPT_EXTENSIONS = new Set([".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ...COMPONENT_EXTENSIONS]);
const TEMPLATE_BLIND_RULE_PATTERN = /\/(?:noUnusedVariables|noUnusedImports|useConst|useImportType)$/;
const PYTHON_EXTENSIONS = new Set([".py"]);
const TEST_PATH_PATTERN = /(?:^|\/)(?:tests?|__tests__|spec|e2e)\/|[._-](?:test|spec)\.[^/]+$|(?:^|\/)(?:test_[^/]*|conftest)\.py$/;
const BIOME_CONFIG_NAMES = ["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];
const RUFF_CONFIG_NAMES = ["ruff.toml", ".ruff.toml"];
const PYTHON_LIMIT_RULES = "C901,PLR0912,PLR1702,BLE001,S110,S112,E722,RUF006,ASYNC";
const PYTHON_GENERAL_RULES = "F,E4,E7,E9,B,ANN,PLR0913";

const LINTER_CONFIG_NAMES = new Set([...BIOME_CONFIG_NAMES, ...RUFF_CONFIG_NAMES, "pyproject.toml", "ty.toml"]);
const TYPE_CONFIG_PATTERN = /^[jt]sconfig.*\.json$/;
const REJECTED_TYPE_CONFIG_RULE = "typescript(tsconfig-error)";

export function isLinterConfigPath(filePath) {
  return LINTER_CONFIG_NAMES.has(path.basename(filePath));
}

export function isTypeConfigPath(filePath) {
  return TYPE_CONFIG_PATTERN.test(path.basename(filePath));
}

function hasExtension(filePath, extensions) {
  return extensions.has(path.extname(filePath).toLowerCase());
}

export function isLintablePath(filePath) {
  return hasExtension(filePath, SCRIPT_EXTENSIONS) || hasExtension(filePath, PYTHON_EXTENSIONS);
}

export function isTestPath(filePath) {
  return TEST_PATH_PATTERN.test(filePath);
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
  const packageRoot = npmGlobalRoots().find((globalRoot) => fs.existsSync(path.join(globalRoot, "oxlint", "bin", "oxlint")));
  if (!packageRoot) return null;
  return {
    command: [process.execPath, path.join(packageRoot, "oxlint", "bin", "oxlint")],
    typeCheckerPath: path.join(packageRoot, "oxlint-tsgolint", "bin", "tsgolint.js"),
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

function oxlintRun({ root, targets, isTypeAware, timeoutMs }) {
  const installation = oxlintInstallation();
  if (!installation) return { findings: [], unjudged: [{ engine: "Oxlint", explanation: "not installed" }] };
  const generalRules = hasAnyFile(root, BIOME_CONFIG_NAMES) ? [] : ["-D", "correctness"];
  const typeAware = isTypeAware ? ["--type-aware"] : [];
  return withRejectedTypeConfigs(root, runEngine({
    engine: "Oxlint",
    root,
    timeoutMs,
    command: [...installation.command, ...generalRules, ...typeAware, "-c", OXLINT_CONFIG_PATH, "--disable-nested-config", "--no-error-on-unmatched-pattern", "-f", "json", "--", ...targets],
    environment: { OXLINT_TSGOLINT_PATH: installation.typeCheckerPath, GOMEMLIMIT: TYPE_CHECKER_MEMORY_LIMIT },
    findingsOf: ({ diagnostics }) => diagnostics.map((diagnostic) => ({
      rule: diagnostic.code ?? "invalid-syntax", path: diagnostic.filename, line: diagnostic.labels[0]?.span.line ?? 1,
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
    command: [...command, "lint", "--reporter=json", "--max-diagnostics=none", "--no-errors-on-unmatched", ...files],
    findingsOf: ({ diagnostics }) => diagnostics
      .filter(({ category, severity }) => category?.startsWith("lint/") && severity !== "info")
      .map(({ category, location, message }) => ({ rule: category, path: location.path, line: location.start?.line ?? 1, message }))
      .filter((finding) => !TEMPLATE_BLIND_RULE_PATTERN.test(finding.rule) || !hasExtension(finding.path, COMPONENT_EXTENSIONS)),
  });
}

function ruffRun({ root, files, timeoutMs, rules }) {
  const ruleArguments = rules === null ? ["--force-exclude"] : [
    "--isolated", "--preview", "--select", rules,
    "--config", "lint.mccabe.max-complexity=15", "--config", "lint.pylint.max-nested-blocks=4",
  ];
  return runEngine({
    engine: "Ruff",
    root,
    timeoutMs,
    command: [...pythonToolCommand("ruff"), "check", "--no-cache", ...ruleArguments, "--output-format=json", "--", ...files],
    findingsOf: (diagnostics) => diagnostics
      .map(({ code, filename, location, message }) => ({ rule: code ?? "invalid-syntax", path: path.relative(root, filename), line: location.row, message }))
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
  if (!hasRuffConfig(request.root)) return [ruffRun({ ...request, files, rules: `${PYTHON_LIMIT_RULES},${PYTHON_GENERAL_RULES}` })];
  return [ruffRun({ ...request, files, rules: PYTHON_LIMIT_RULES }), ruffRun({ ...request, files, rules: null })];
}

function pythonRuns(request, files) {
  if (files.length === 0) return [];
  const targets = presentPaths(request.root, request.targets ?? files);
  const types = request.isTypeAware && targets.length > 0 ? [tyRun({ ...request, targets })] : [];
  return [...ruffRuns(request, presentPaths(request.root, files)), ...types];
}

export function lintFindings({ root, files, targets, isTypeAware, timeoutMs }) {
  const request = { root, targets, isTypeAware, timeoutMs };
  const engineRuns = [
    ...scriptRuns(request, files.filter((filePath) => hasExtension(filePath, SCRIPT_EXTENSIONS))),
    ...pythonRuns(request, files.filter((filePath) => hasExtension(filePath, PYTHON_EXTENSIONS))),
  ];
  return { findings: engineRuns.flatMap(({ findings }) => findings), unjudged: engineRuns.flatMap(({ unjudged }) => unjudged) };
}
