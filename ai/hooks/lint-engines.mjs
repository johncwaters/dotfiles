import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { clippyRuns } from "./clippy-engine.mjs";
import { explanationLineOf, runEngine, STOPPABLE_TREE_COMMAND } from "./engine-process.mjs";
import { extensionOf, judgedPathOf } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath, isSizeExemptPath, isTestPath, lineCountOf } from "./size-scanner.mjs";
import { biomeCmd, miseDataDirectory, npmGlobalRoots, pythonBin, pythonToolCommand } from "./validate-file.mjs";

const RULE_DIRECTORY = path.join(import.meta.dirname, "..", "lint");
const TYPE_CHECKER_MEMORY_LIMIT = "1GiB";
const COMPONENT_EXTENSIONS = new Set([".astro", ".vue", ".svelte"]);
const SCRIPT_EXTENSIONS = new Set([".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ...COMPONENT_EXTENSIONS]);
const TEMPLATE_BLIND_RULE_PATTERN = /\/(?:noUnusedVariables|noUnusedImports|useConst|useImportType)$/;
const TYPED_EXTENSIONS = new Set([".ts", ".tsx", ".mts", ".cts"]);
const PYTHON_EXTENSIONS = new Set([".py"]);
const SHELL_EXTENSIONS = new Set([".sh", ".bash"]);
const RUST_EXTENSIONS = new Set([".rs"]);
const GO_EXTENSIONS = new Set([".go"]);
const DART_EXTENSIONS = new Set([".dart"]);
const STAMP_ONLY_EXTENSIONS = new Set(["", ...SHELL_EXTENSIONS, ...RUST_EXTENSIONS, ...GO_EXTENSIONS, ...DART_EXTENSIONS]);
const SHELL_CODES_NEEDING_OTHER_FILES = ["SC1090", "SC1091", "SC2034", "SC2148", "SC2153", "SC2154", "SC2317", "SC2329"];
const SHELL_CODES_GUESSING_INTENT = ["SC2016"];
const SHELL_PARSE_CODES = new Set([1072, 1073]);
const UNSUPPORTED_SHELL_CODE = 1071;
const SHELL_CHECKER_MEMORY_KILOBYTES = 3_000_000;
const LEAKED_ANY_RULE_PATTERN = /^typescript\(no-unsafe-(?:argument|assignment|call|member-access|return)\)$/;
const ERROR_TYPED_PATTERN = /error typed|`error` type|of type error|error array type/;
const COMPILER_RULE_PATTERN = /^typescript\((TS\d+)\)$/;
const UNRESOLVED_TYPE_CODES = new Set(["TS2304", "TS2305", "TS2307", "TS2318", "TS2503", "TS2580", "TS2583", "TS2584", "TS2591", "TS2592", "TS2593", "TS2688", "TS2732", "TS2792", "TS7016"]);
const RECURSION_RULE = "house(no-recursion)";
const FUNCTION_SIZE_RULES = new Set(["eslint(max-lines-per-function)", "PLR0915", "clippy::too_many_lines"]);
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
  const { limitRules, generalRules, limits, settings } = JSON.parse(fs.readFileSync(path.join(directory, "ruff-rules.json"), "utf8"));
  return { directory, oxlintConfigPath: path.join(directory, "oxlint.json"), pythonLimitRules: limitRules, pythonGeneralRules: generalRules, pythonSettings: { ...limits, ...settings } };
}

function hasExtension(filePath, extensions) {
  return extensions.has(path.extname(filePath).toLowerCase());
}

export function isLintablePath(filePath) {
  return hasExtension(filePath, SCRIPT_EXTENSIONS) || hasExtension(filePath, PYTHON_EXTENSIONS);
}

export function isStampLintedPath(filePath) {
  return isLintablePath(filePath) || STAMP_ONLY_EXTENSIONS.has(extensionOf(filePath));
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
    command: [...STOPPABLE_TREE_COMMAND, process.execPath, path.join(packageRoot, "oxlint", "bin", "oxlint")],
    typeCheckerPath: path.join(typeCheckerRoot, "oxlint-tsgolint", "bin", "tsgolint.js"),
  };
}

function oxlintRun({ root, targets, isTypeAware, timeoutMs, ruleSet }) {
  const installation = oxlintInstallation();
  if (!installation) return { findings: [], unjudged: [{ engine: "Oxlint", explanation: "not installed" }] };
  const generalRules = hasAnyFile(root, BIOME_CONFIG_NAMES) ? [] : ["-D", "correctness"];
  const typeAware = isTypeAware ? ["--type-aware", "--type-check"] : [];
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
    ...Object.entries(ruleSet.pythonSettings).flatMap(([setting, value]) => ["--config", `${setting}=${JSON.stringify(value)}`]),
  ];
  return runEngine({
    engine: "Ruff",
    root,
    timeoutMs,
    command: [...pythonToolCommand("ruff"), "check", "--no-cache", ...ruleArguments, "--output-format=json", "--", ...files],
    findingsOf: (diagnostics) => diagnostics
      .map(({ code, filename, location, message }) => ({ rule: code ?? UNPARSED_RULE, path: path.relative(root, filename), line: location.row, message }))
      .filter((finding) => finding.rule === "ANN401" || !finding.rule.startsWith("ANN") || !isTestPath(finding.path)),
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

function shellCheckRuns({ root, timeoutMs }, engine, files) {
  if (files.length === 0) return [];
  const miseBinary = path.join(miseDataDirectory(), "installs", "shellcheck", "latest", ".mise-bins", "shellcheck");
  const excludedCodes = [...SHELL_CODES_NEEDING_OTHER_FILES, ...SHELL_CODES_GUESSING_INTENT].join(",");
  const { findings, unjudged } = runEngine({
    engine,
    root,
    timeoutMs,
    command: [
      "sh", "-c", 'ulimit -v "$0" 2>/dev/null; exec "$@"', String(SHELL_CHECKER_MEMORY_KILOBYTES),
      fs.existsSync(miseBinary) ? miseBinary : "shellcheck", "--norc", "--severity=info", `--exclude=${excludedCodes}`, "--format=json1", "--", ...files,
    ],
    environment: { SHELLCHECK_OPTS: "" },
    findingsOf: ({ comments }) => comments.map(({ code, file, line, message }) => ({ rule: SHELL_PARSE_CODES.has(code) ? UNPARSED_RULE : `SC${code}`, path: file, line, message })),
  });
  const isUnsupported = ({ rule }) => rule === `SC${UNSUPPORTED_SHELL_CODE}`;
  return [{
    findings: findings.filter((finding) => !isUnsupported(finding)),
    unjudged: [...unjudged, ...findings.filter(isUnsupported).map(({ path: filePath }) => ({ engine, explanation: `${filePath} is written for a shell it cannot read` }))],
  }];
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

function foldersAbove(root, filePath) {
  const folderNames = path.dirname(filePath).split(path.sep).filter((folderName) => folderName !== ".");
  return [root, ...folderNames.map((_folderName, index) => path.join(root, ...folderNames.slice(0, index + 1)))].reverse();
}

function declaredPackagesIn(packagePath) {
  try {
    const { dependencies, devDependencies } = JSON.parse(fs.readFileSync(packagePath, "utf8"));
    return Object.keys({ ...dependencies, ...devDependencies });
  } catch {
    return [];
  }
}

function hasMissingPackage(root, filePath) {
  const folders = foldersAbove(root, filePath);
  const packageFolder = folders.find((folder) => fs.existsSync(path.join(folder, "package.json")));
  if (!packageFolder) return false;
  return declaredPackagesIn(path.join(packageFolder, "package.json")).some((packageName) => !folders.some((folder) => fs.existsSync(path.join(folder, "node_modules", packageName))));
}

function withoutUnprovenLeaks(root, findings) {
  const isErrorTyped = ({ rule, message }) => LEAKED_ANY_RULE_PATTERN.test(rule) && ERROR_TYPED_PATTERN.test(message.replace(/\[.*\]/, ""));
  const isUnresolvedType = (finding) => UNRESOLVED_TYPE_CODES.has(finding.rule.match(COMPILER_RULE_PATTERN)?.[1]) || isErrorTyped(finding);
  const unresolvedPaths = new Set(findings.filter(isUnresolvedType).map(({ path: filePath }) => filePath));
  const leakPaths = new Set(findings.filter(isLeakedAny).map(({ path: filePath }) => filePath));
  for (const leakPath of leakPaths) {
    if (hasMissingPackage(root, leakPath)) unresolvedPaths.add(leakPath);
  }
  const isProven = ({ path: filePath }) => hasExtension(filePath, TYPED_EXTENSIONS) && !unresolvedPaths.has(filePath);
  const judged = findings.filter((finding) => !COMPILER_RULE_PATTERN.test(finding.rule) && (!isLeakedAny(finding) || isProven(finding)));
  return { judged, unresolvedPaths };
}

export function isLeakedAny({ rule }) {
  return LEAKED_ANY_RULE_PATTERN.test(rule);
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
    findingsOf: (scannedRows) => scannedRows.map((row) => ({ rule: RECURSION_RULE, ...row })).filter(({ rule, path: filePath }) => rule !== "house(no-shadow)" || !isTestPath(filePath)),
  });
  return {
    findings: rows.filter(({ unread }) => unread === undefined),
    unjudged: [...unjudged, ...rows.flatMap(({ unread }) => (unread === undefined ? [] : [{ engine, explanation: explanationLineOf(unread).replaceAll(root, "").slice(0, 200) }]))],
  };
}

function recursionRuns(request, files) {
  const filesWith = (extensions) => presentPaths(request.root, files.filter((filePath) => hasExtension(filePath, extensions)));
  const isAuthored = (filePath) => !isGeneratedPath(filePath) && !hasGeneratedHeader(fs.readFileSync(path.join(request.root, filePath), "utf8"));
  return [
    recursionRun(request, "Recursion scan", [process.execPath], "recursion-scanner.mjs", filesWith(SCRIPT_EXTENSIONS)),
    recursionRun(request, "Rust recursion scan", [process.execPath], "recursion-scanner.mjs", filesWith(RUST_EXTENSIONS)),
    recursionRun(request, "Go recursion scan", [process.execPath], "recursion-scanner.mjs", filesWith(GO_EXTENSIONS).filter(isAuthored)),
    recursionRun(request, "Dart recursion scan", [process.execPath], "recursion-scanner.mjs", filesWith(DART_EXTENSIONS).filter(isAuthored)),
    recursionRun(request, "Python scan", [pythonBin(), "-I"], "recursion-scanner.py", filesWith(PYTHON_EXTENSIONS)),
  ];
}

function limitRuns(request, files) {
  return [
    ...scriptRuns(request, files.filter((filePath) => hasExtension(filePath, SCRIPT_EXTENSIONS))),
    ...pythonRuns(request, files.filter((filePath) => hasExtension(filePath, PYTHON_EXTENSIONS))),
  ];
}

function pythonScriptRuns(request, scripts) {
  if (scripts.length === 0) return [];
  return [...ruffRuns(request, scripts), recursionRun(request, "Python scan", [pythonBin(), "-I"], "recursion-scanner.py", scripts)];
}

function judgedRuns(root, engineRuns) {
  const { judged, unresolvedPaths } = withoutUnprovenLeaks(root, engineRuns.flatMap(({ findings }) => findings));
  return {
    findings: judged.filter((finding) => isCountedFinding(root, finding)).map(withWeight),
    unjudged: engineRuns.flatMap(({ unjudged }) => unjudged),
    unresolvedPaths,
  };
}

export function importCircleFindings(request, files) {
  const scripts = presentPaths(request.root, files.filter((filePath) => hasExtension(filePath, SCRIPT_EXTENSIONS)));
  return judgedRuns(request.root, [recursionRun(request, "Import circle scan", [process.execPath], "import-circles.mjs", scripts)]);
}

function shebangPathIn(root, filePath) {
  const absolutePath = path.join(root, filePath);
  if (!fs.lstatSync(absolutePath, { throwIfNoEntry: false })?.isFile()) return null;
  const content = fs.readFileSync(absolutePath, "utf8");
  return content.startsWith("#!") ? judgedPathOf(filePath, content) : null;
}

function shebangScriptsIn({ root, comparedRoots = [root] }, files) {
  const plainFiles = files.filter((filePath) => extensionOf(filePath) === "" && fs.lstatSync(path.join(root, filePath), { throwIfNoEntry: false })?.isFile());
  const scripts = plainFiles.map((filePath) => ({ filePath, judgedPath: [root, ...comparedRoots].map((comparedRoot) => shebangPathIn(comparedRoot, filePath)).find((judgedPath) => judgedPath !== null) ?? "" }));
  const scriptsWith = (extensions) => scripts.filter(({ judgedPath }) => hasExtension(judgedPath, extensions)).map(({ filePath }) => filePath);
  return { shellScripts: scriptsWith(SHELL_EXTENSIONS), pythonScripts: scriptsWith(PYTHON_EXTENSIONS) };
}

export function lintFindings({ root, files, targets, isTypeAware, timeoutMs, buildDirectory, comparedRoots, ruleSet = ruleSetIn(RULE_DIRECTORY) }) {
  const request = { root, targets, isTypeAware, timeoutMs, buildDirectory, comparedRoots, ruleSet };
  const { shellScripts, pythonScripts } = shebangScriptsIn(request, files);
  const shellFiles = presentPaths(root, files.filter((filePath) => hasExtension(filePath, SHELL_EXTENSIONS)));
  const rustFiles = files.filter((filePath) => hasExtension(filePath, RUST_EXTENSIONS));
  return judgedRuns(root, [...limitRuns(request, files), ...recursionRuns(request, files), ...pythonScriptRuns(request, pythonScripts), ...shellCheckRuns(request, "ShellCheck", shellFiles), ...shellCheckRuns(request, "ShellCheck on scripts without an extension", shellScripts), ...clippyRuns(request, rustFiles)]);
}

export function functionSizeSyntaxFor(filePath) {
  return isLintablePath(filePath) && !isSizeExemptPath(filePath) ? { filePath } : null;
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
