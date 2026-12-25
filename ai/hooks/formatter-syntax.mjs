import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const DART_PARSE_FAILURE_EXIT = 65;
const DART_ERROR_RE = /line (\d+), column (\d+) of [^:]*:\s*(.*)/;
const RUST_ERROR_RE = /^error(?:\[E\d+\])?: (.*)\n\s*--> <stdin>:(\d+):(\d+)/m;
const RUST_EDITIONS = ["2024", "2021", "2018", "2015"];
const OUTSIDE_ANY_REPO = path.parse(os.homedir()).root;

export const SPAWN_OPTS = {
  encoding: "utf8",
  timeout: 10000,
  maxBuffer: 16 * 1024 * 1024,
};

export function runStdin(executable, commandArguments, input) {
  return spawnSync(executable, commandArguments, { ...SPAWN_OPTS, input });
}

export function exists(filePath) {
  try {
    return Boolean(filePath) && fs.existsSync(filePath);
  } catch {
    return false;
  }
}

export function loc(line, column) {
  return `line ${line}, column ${column}`;
}

function firstInstalled(overridePath, relativePaths, extraFolders = []) {
  const folders = [...(process.env.PATH || "").split(path.delimiter).filter(Boolean), ...extraFolders];
  const candidates = folders.flatMap((folder) => relativePaths.map((relativePath) => path.join(folder, relativePath)));
  return [overridePath, ...candidates].find(exists) ?? null;
}

export function validateDart(content) {
  const flutterDart = path.join("cache", "dart-sdk", "bin", "dart");
  const executable = firstInstalled(process.env.DART_BIN, ["dart", flutterDart]);
  if (!executable) return null;
  const formatProcess = runStdin(executable, ["format", "--output=none", "--stdin-name=main.dart"], content);
  if (formatProcess.error || formatProcess.status !== DART_PARSE_FAILURE_EXIT) return null;
  const [, line, column, problem] = DART_ERROR_RE.exec(formatProcess.stderr || formatProcess.stdout || "") ?? [];
  return {
    where: line ? loc(line, column) : null,
    why: line ? `invalid Dart: ${problem.trim()}` : "invalid Dart (the file would not parse)",
    fix: "Check near the reported position or your last edit for an unbalanced brace, parenthesis, bracket, or a missing semicolon.",
  };
}

export function validateRust(content) {
  const executable = firstInstalled(process.env.RUSTFMT_BIN, ["rustfmt"], [path.join(process.env.HOME || os.homedir(), ".cargo", "bin")]);
  if (!executable) return null;
  const includedExpression = `fn wrapped() { let _ =\n${content}\n;}`;
  const readings = [...RUST_EDITIONS.map((edition) => [edition, content]), ["2021", includedExpression]];
  const errors = [];
  for (const [edition, input] of readings) {
    const formatProcess = spawnSync(executable, ["--edition", edition], { ...SPAWN_OPTS, cwd: OUTSIDE_ANY_REPO, input });
    const syntaxError = RUST_ERROR_RE.exec(formatProcess.stderr || "");
    if (!syntaxError) return null;
    errors.push(syntaxError);
  }
  const [, problem, line, column] = errors[0];
  return { where: loc(line, column), why: `invalid Rust: ${problem}`, fix: "Check near the reported position for a missing semicolon, brace, parenthesis, quote, or expression." };
}
