#!/usr/bin/env node
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { runGit } from "./git-probes.mjs";
import { reconstruct } from "./edit-replay.mjs";
import { addedViolations, lintSkillFile, skillDirectoryOf } from "./skill-lint.mjs";

const TEXT_EXTS = new Set([
  ".json", ".jsonc", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".mts", ".cts",
  ".py", ".dart", ".md", ".txt", ".yml", ".yaml", ".toml", ".css", ".html",
  ".sh", ".env", ".xml", ".svg",
]);

const BIOME_EXTS = new Set([
  ".json", ".jsonc", ".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".tsx", ".jsx", ".css",
]);

const FIX_CTRL =
  "Remove the character (it usually comes from a bad copy-paste or a non-UTF-8 source), re-type the affected text, and save as UTF-8.";

const DOC_SIZE_CAPS = {
  "agents.md": 16384,
  "claude.md": 16384,
};

const REVIEW_LADDER_PATH_SUFFIXES = [
  "skills/landing/SKILL.md",
  "skills/gating-reviews/SKILL.md",
  "skills/gating-reviews/subskills/review.md",
  "skills/reviewing-code/SKILL.md",
  "skills/gating-reviews/subskills/fix.md",
  "workflows/qa-swarm.js",
  "skills/challenging-plans/SKILL.md",
  "skills/reviewing-prs/SKILL.md",
  "skills/landing/subskills/recovery.md",
  "agents/qa-code-reviewer.md",
  "agents/boundary-reviewer.md",
  "agents/architecture-reviewer.md",
  "agents/redteam-reviewer.md",
  "agents/security-reviewer.md",
  "agents/plan-challenger.md",
  "workflows/plan-challenge.js",
];

function denialReason(filePath, diagnostic) {
  return [
    `File-format guard blocked this write to ${path.basename(filePath)}.`,
    diagnostic.where ? `Where: ${diagnostic.where}` : null,
    `Why: ${diagnostic.why}`,
    diagnostic.fix ? `Fix: ${diagnostic.fix}` : null,
    "(Only syntax/format, invalid characters, instruction-file size, and skill structure are gated here, not type or lint errors.)",
  ]
    .filter(Boolean)
    .join("\n");
}

function posOf(content, index) {
  let line = 1;
  let col = 1;
  const end = Math.min(index, content.length);
  for (let i = 0; i < end; i++) {
    if (content.charCodeAt(i) === 0x0a) {
      line++;
      col = 1;
      continue;
    }
    col++;
  }
  return { line, column: col };
}

function loc(line, column) {
  return `line ${line}, column ${column}`;
}

function charScanError(text, classify) {
  for (let i = 0; i < text.length; i++) {
    const hit = classify(text.charCodeAt(i));
    if (!hit) continue;
    const { line, column } = posOf(text, i);
    return { where: loc(line, column), ...hit };
  }
  return null;
}

function classifyControlChar(c) {
  if (c >= 0x20 && c < 0x7f) return null;
  const allowed = c === 0x09 || c === 0x0a || c === 0x0c || c === 0x0d;
  const bad = c === 0xfffd || (c <= 0x1f && !allowed) || (c >= 0x7f && c <= 0x9f);
  if (!bad) return null;
  if (c === 0x00) return { why: "contains a NUL byte (U+0000)", fix: FIX_CTRL };
  if (c === 0xfffd) {
    return {
      why: "contains the Unicode replacement character (U+FFFD), a sign of broken/mis-decoded encoding",
      fix: "The text was decoded with the wrong encoding. Re-read the source and re-type the affected text, then save as UTF-8.",
    };
  }
  const hex = c.toString(16).toUpperCase().padStart(4, "0");
  return { why: `contains a stray control character (U+${hex})`, fix: FIX_CTRL };
}

function controlCharError(content) {
  return charScanError(content, classifyControlChar);
}

function realPathOrSelf(dir) {
  try {
    return fs.realpathSync(dir);
  } catch {
    return dir;
  }
}

function alwaysLoadedDocDirs() {
  const claudeDir = path.join(os.homedir(), ".claude");
  const dirs = [claudeDir];
  try {
    dirs.push(path.dirname(fs.realpathSync(path.join(claudeDir, "AGENTS.md"))));
  } catch {
    return dirs;
  }
  return dirs;
}

function holdsAlwaysLoadedDocs(dir) {
  const resolvedDir = realPathOrSelf(dir);
  for (const candidate of alwaysLoadedDocDirs()) {
    if (realPathOrSelf(candidate) === resolvedDir) return true;
  }
  return exists(path.join(dir, ".git"));
}

function gitOutput(directory, gitArguments) {
  const gitProcess = runGit(directory, gitArguments, { timeout: 2000 });
  if (gitProcess.error || gitProcess.status !== 0) return null;
  return String(gitProcess.stdout || "").trim();
}

function committedByteSize(filePath) {
  const resolvedPath = fs.realpathSync(filePath);
  const repositoryRoot = gitOutput(path.dirname(resolvedPath), ["rev-parse", "--show-toplevel"]);
  if (!repositoryRoot) return null;
  const pathInRepository = path.relative(repositoryRoot, resolvedPath).split(path.sep).join("/");
  const committedSizeText = gitOutput(repositoryRoot, ["cat-file", "-s", `HEAD:${pathInRepository}`]);
  if (!committedSizeText || !/^\d+$/.test(committedSizeText)) return null;
  return Number(committedSizeText);
}

function reviewLadderCeiling(filePath) {
  const committedSize = committedByteSize(filePath);
  if (committedSize !== null) return { bytes: committedSize, label: "committed" };
  return { bytes: fs.statSync(filePath).size, label: "prior" };
}

function isOutsideDotfilesCheckout(filePath) {
  const repositoryRoot = gitOutput(path.dirname(realPathOrSelf(filePath)), ["rev-parse", "--show-toplevel"]);
  return repositoryRoot !== null && !exists(path.join(repositoryRoot, "ai", "hooks", "validate-file.mjs"));
}

function reviewLadderGrowthError(filePath, content) {
  const normalizedPath = path.posix.normalize(filePath.replace(/\\/g, "/"));
  const isReviewLadderFile = REVIEW_LADDER_PATH_SUFFIXES.some(
    (suffix) => normalizedPath === suffix || normalizedPath.endsWith(`/${suffix}`),
  );
  if (!isReviewLadderFile || !exists(filePath) || isOutsideDotfilesCheckout(filePath)) return null;
  let ceiling;
  try {
    ceiling = reviewLadderCeiling(filePath);
  } catch {
    return null;
  }
  const size = Buffer.byteLength(content, "utf8");
  if (size <= ceiling.bytes) return null;
  return {
    where: `${size} bytes, ${ceiling.label} ${ceiling.bytes}`,
    why: `${path.posix.basename(normalizedPath)} is a review-ladder file and may not grow; ceremony accumulates one reasonable rule at a time`,
    fix: "Retire an existing rule or step to make room for the new one, or drop the addition.",
  };
}

function docSizeError(filePath, content) {
  const ladderGrowthError = reviewLadderGrowthError(filePath, content);
  if (ladderGrowthError) return ladderGrowthError;
  const name = path.basename(filePath);
  const cap = DOC_SIZE_CAPS[name.toLowerCase()];
  if (!cap) return null;
  if (!holdsAlwaysLoadedDocs(path.dirname(path.resolve(filePath)))) return null;
  const size = Buffer.byteLength(content, "utf8");
  if (size <= cap) return null;
  let priorSize = 0;
  try {
    priorSize = exists(filePath) ? fs.statSync(filePath).size : 0;
  } catch {
    return null;
  }
  if (size <= priorSize) return null;
  return {
    where: `${size} bytes, cap ${cap}`,
    why: `${name} is loaded into every session, and this write grows it past its size cap`,
    fix: "Cut existing lines to make room, move the material into a file loaded on demand, or drop it. Raise the entry in DOC_SIZE_CAPS only when the file has genuinely earned the extra budget.",
  };
}

function skillStructureError(filePath, content) {
  if (!skillDirectoryOf(filePath)) return null;
  const priorContent = exists(filePath) ? fs.readFileSync(filePath, "utf8") : "";
  const priorViolations = priorContent ? lintSkillFile(filePath, priorContent) : [];
  const added = addedViolations(priorViolations, lintSkillFile(filePath, content));
  if (added.length === 0) return null;
  return {
    where: added.map((found) => `line ${found.line}: ${found.message}`).join("; "),
    why: "skill files follow one parseable structure (ai/hooks/skill-lint.mjs), and this write adds violations",
    fix: [...new Set(added.map((found) => found.fix))].join(" "),
  };
}

function exists(p) {
  try {
    return !!p && fs.existsSync(p);
  } catch {
    return false;
  }
}

export const miseDataDirectory = () => process.env.MISE_DATA_DIR || path.join(process.env.XDG_DATA_HOME || path.join(process.env.HOME || os.homedir(), ".local", "share"), "mise");
export function npmGlobalRoots() {
  const miseInstalls = path.join(miseDataDirectory(), "installs");
  const miseRoots = exists(miseInstalls) ? fs.readdirSync(miseInstalls).filter((name) => name.startsWith("npm-")).flatMap((name) => [path.join(miseInstalls, name, "latest", "node_modules"), path.join(miseInstalls, name, "latest", "lib", "node_modules")]) : [];
  return [
    ...miseRoots,
    path.resolve(path.dirname(process.execPath), "..", "lib", "node_modules"),
    ...(process.env.npm_config_prefix ? [path.join(process.env.npm_config_prefix, "lib", "node_modules")] : []),
    path.join(process.env.HOME || os.homedir(), ".npm-global", "lib", "node_modules"),
    "/usr/local/lib/node_modules",
    "/usr/lib/node_modules",
  ];
}

export function biomeCmd() {
  if (exists(process.env.BIOME_BIN)) return [process.env.BIOME_BIN];
  for (const globalRoot of npmGlobalRoots()) {
    const packageRoot = path.join(globalRoot, "@biomejs", "biome");
    const exe = path.join(
      packageRoot, "node_modules", "@biomejs",
      `cli-${process.platform}-${process.arch}`, "biome"
    );
    if (exists(exe)) return [exe];
    const shim = path.join(packageRoot, "bin", "biome");
    if (exists(shim)) return [process.execPath, shim];
  }
  for (const dir of (process.env.PATH || "").split(path.delimiter)) {
    if (!dir) continue;
    const direct = path.join(dir, "biome");
    if (exists(direct)) return [direct];
  }
  return null;
}

const SPAWN_OPTS = {
  encoding: "utf8",
  timeout: 10000,
  maxBuffer: 16 * 1024 * 1024,
};

function runStdin(bin, args, input) {
  return spawnSync(bin, args, { ...SPAWN_OPTS, input });
}

function validateJson(content) {
  try {
    JSON.parse(content);
    return null;
  } catch (e) {
    const m = /line (\d+) column (\d+)/.exec(e.message);
    return {
      where: m ? loc(m[1], m[2]) : null,
      why: "invalid JSON: " + e.message,
      fix: "Check for a trailing comma, an unquoted key, a missing or extra brace/bracket, or an unterminated string near the reported position.",
    };
  }
}

const WORKFLOW_META_EXPORT = "export const meta =";

function isWorkflowScript(filePath, content) {
  const directoryNames = path.dirname(path.resolve(filePath)).split(path.sep);
  return (
    path.extname(filePath) === ".js" &&
    directoryNames.includes("workflows") &&
    content.startsWith(WORKFLOW_META_EXPORT)
  );
}

const AsyncFunction = Object.getPrototypeOf(async () => {}).constructor;

function blankWorkflowExport(content) {
  return content.replace("export", " ".repeat("export".length));
}

function wrapWorkflowBodyAsFunction(workflowBody) {
  return `(async () => {\n${workflowBody}\n});`;
}

function hasWorkflowBodySyntaxError(workflowBody) {
  try {
    new AsyncFunction(workflowBody);
    return false;
  } catch (compileError) {
    return compileError instanceof SyntaxError;
  }
}

function harvestBiomeDiagnostic(content, filePath, cmd, wrapperLineCount = 0) {
  if (!cmd) return null;
  let dir = null;
  try {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), "ccfmt-"));
    const f = path.join(dir, path.basename(filePath));
    fs.writeFileSync(f, content);
    const [bin, ...pre] = cmd;
    const r = spawnSync(bin, [...pre, "check", "--reporter=json", "--max-diagnostics=10", f], SPAWN_OPTS);
    const out = String(r.stdout || "");
    const at = out.indexOf("{");
    if (at < 0) return null;
    const j = JSON.parse(out.slice(at));
    const d = (j.diagnostics || []).find((x) => x && x.category === "parse");
    if (!d) return null;
    const start = d.location && d.location.start;
    const where = start ? loc(start.line - wrapperLineCount, start.column) : null;
    const why = typeof d.message === "string" ? d.message : String(d.message || "parse error");
    let fix = null;
    for (const a of d.advices || []) {
      const t = a && typeof a.text === "string" ? a.text.trim() : null;
      if (t && t !== why) {
        fix = t;
        break;
      }
    }
    return { where, why: why.replace(/\s+$/, ""), fix };
  } catch {
    return null;
  } finally {
    if (dir) {
      try {
        fs.rmSync(dir, { recursive: true, force: true });
      } catch {}
    }
  }
}

const BIOME_PARSE_HEADER = /^(.*):\d+:\d+ parse\b/;
const BIOME_CONFIGURATION_FAILURE = /^configuration\b/m;

function reportsParseErrorIn(formatOutput, stdinFileName) {
  if (BIOME_CONFIGURATION_FAILURE.test(formatOutput)) return false;
  return formatOutput.split("\n").some((outputLine) => {
    const headerPath = BIOME_PARSE_HEADER.exec(outputLine)?.[1];
    return headerPath !== undefined && path.basename(headerPath) === stdinFileName;
  });
}

function judgeWithBiome(content, filePath, engineCommand) {
  if (!engineCommand) return "absent";
  const [executable, ...leadingArguments] = engineCommand;
  const stdinFileName = path.basename(filePath);
  const formatProcess = runStdin(executable, [...leadingArguments, "format", `--stdin-file-path=${stdinFileName}`], content);
  if (formatProcess.error) return "cannotJudge";
  if (formatProcess.status === 0) return "valid";
  const formatOutput = [formatProcess.stderr || "", formatProcess.stdout || ""].join("\n");
  return reportsParseErrorIn(formatOutput, stdinFileName) ? "parseError" : "cannotJudge";
}

function validateWithBiome(content, ext, filePath) {
  const engineCommand = biomeCmd();
  const verdict = judgeWithBiome(content, filePath, engineCommand);
  if (verdict === "valid") return null;
  if (verdict !== "parseError") return ext === ".json" ? validateJson(content) : null;
  const isWorkflow = isWorkflowScript(filePath, content);
  const workflowBody = isWorkflow ? blankWorkflowExport(content) : null;
  if (isWorkflow && !hasWorkflowBodySyntaxError(workflowBody)) return null;
  const parsedContent = isWorkflow ? wrapWorkflowBodyAsFunction(workflowBody) : content;
  const harvested = harvestBiomeDiagnostic(parsedContent, filePath, engineCommand, isWorkflow ? 1 : 0);
  if (harvested) return harvested;
  const label = ext === ".json" || ext === ".jsonc" ? "JSON" : ext.slice(1).toUpperCase();
  return {
    where: null,
    why: `invalid ${label} syntax (the file would not parse)`,
    fix: "Check near your last edit for an unbalanced bracket, brace, parenthesis, quote, or a stray/missing comma.",
  };
}

// Most distros ship only `python3`, so the PATH scan precedes the bare `python` fallback.
export function pythonBin() {
  if (exists(process.env.PYTHON_BIN)) return process.env.PYTHON_BIN;
  for (const dir of (process.env.PATH || "").split(path.delimiter)) {
    if (!dir) continue;
    const direct = path.join(dir, "python3");
    if (exists(direct)) return direct;
  }
  return "python";
}

export function pythonToolCommand(toolName) {
  const miseBinary = path.join(miseDataDirectory(), "installs", toolName, "latest", ".mise-bins", toolName);
  return exists(miseBinary) ? [miseBinary] : [pythonBin(), "-c", `import sys; sys.path = [entry for entry in sys.path if entry]; import runpy; runpy.run_module("${toolName}", run_name="__main__")`];
}

function validatePython(content) {
  const [python, ...ruffArguments] = pythonToolCommand("ruff");
  const r = runStdin(python, [...ruffArguments, "format", "--stdin-filename", "f.py", "-"], content);
  if (r.error || r.status === 0) return null;
  const err = (r.stderr || r.stdout || "").trim();
  // Missing Ruff must fail open under the shared decision-engine contract.
  if (/No module named ['"]?ruff/.test(err)) return null;
  const m = /Failed to parse [^\s:]*:(\d+):(\d+):\s*(.*)/.exec(err);
  if (m) {
    return {
      where: loc(m[1], m[2]),
      why: "invalid Python: " + m[3].trim(),
      fix: "Check for a missing parenthesis, colon, or comma, or a bad indentation near the reported position.",
    };
  }
  return {
    where: null,
    why: "invalid Python: " + (err.split("\n").pop() || "parse error"),
    fix: "Check for a syntax error near your last edit.",
  };
}

// Flutter keeps its real dart under `cache/dart-sdk/bin`; null here means fail open for .dart.
function dartBin() {
  if (exists(process.env.DART_BIN)) return process.env.DART_BIN;
  for (const dir of (process.env.PATH || "").split(path.delimiter)) {
    if (!dir) continue;
    const direct = path.join(dir, "dart");
    if (exists(direct)) return direct;
    const flutter = path.join(dir, "cache", "dart-sdk", "bin", "dart");
    if (exists(flutter)) return flutter;
  }
  return null;
}

function validateDart(content) {
  const bin = dartBin();
  if (!bin) return null;
  const r = runStdin(bin, ["format", "--output=none", "--stdin-name=main.dart"], content);
  if (r.error || r.status !== 65) return null;
  const out = (r.stderr || r.stdout || "").trim();
  const m = /line (\d+), column (\d+) of [^:]*:\s*(.*)/.exec(out);
  if (m) {
    return {
      where: loc(m[1], m[2]),
      why: "invalid Dart: " + m[3].trim(),
      fix: "Check for a missing semicolon, brace, parenthesis, or bracket near the reported position.",
    };
  }
  return {
    where: null,
    why: "invalid Dart (the file would not parse)",
    fix: "Check near your last edit for an unbalanced brace, parenthesis, bracket, or a missing semicolon.",
  };
}

function validate(filePath, content) {
  const ext = path.extname(filePath).toLowerCase();
  const size = docSizeError(filePath, content);
  if (size) return size;
  const skillStructure = skillStructureError(filePath, content);
  if (skillStructure) return skillStructure;
  if (TEXT_EXTS.has(ext)) {
    const cc = controlCharError(content);
    if (cc) return cc;
  }
  if (ext === ".py") return validatePython(content);
  if (ext === ".dart") return validateDart(content);
  if (BIOME_EXTS.has(ext)) return validateWithBiome(content, ext, filePath);
  return null;
}

const ENGINE_PROBE_EXIT_CODES = { valid: 0, parseError: 1, cannotJudge: 1, absent: 2 };
if (process.argv[2] === "--probe-engine") {
  process.chdir(path.sep);
  process.exit(ENGINE_PROBE_EXIT_CODES[judgeWithBiome('{"probe":true}\n', "probe.json", biomeCmd())]);
}

export function fileFormatDenials(changes) {
  const denials = [];
  for (const change of changes) {
    const toolInput = change.tool_input || {};
    const filePath = toolInput.file_path || toolInput.filePath;
    if (!filePath) continue;
    const content = reconstruct(toolInput, filePath);
    if (content === undefined) continue;
    const diagnostic = validate(filePath, content);
    if (diagnostic) denials.push(denialReason(filePath, diagnostic));
  }
  return denials;
}
