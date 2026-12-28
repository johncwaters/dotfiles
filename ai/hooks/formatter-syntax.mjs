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

function onPath(relativePaths) {
  const folders = (process.env.PATH || "").split(path.delimiter).filter(Boolean);
  return folders.flatMap((folder) => relativePaths.map((relativePath) => path.join(folder, relativePath)));
}

function firstInstalled(overridePath, relativePaths) {
  return [overridePath, ...onPath(relativePaths)].find(exists) ?? null;
}

function accountHome() {
  try {
    return os.userInfo().homedir;
  } catch {
    return os.homedir();
  }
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

function rustSyntaxErrors(executable, readings) {
  const options = { ...SPAWN_OPTS, cwd: OUTSIDE_ANY_REPO, env: { ...process.env, RUSTUP_AUTO_INSTALL: "0" } };
  const errors = [];
  for (const [edition, input] of readings) {
    const formatProcess = spawnSync(executable, ["--edition", edition], { ...options, input });
    const syntaxError = RUST_ERROR_RE.exec(formatProcess.stderr || "");
    if (!syntaxError) return errors.length === 0 && formatProcess.status !== 0 ? null : [];
    errors.push(syntaxError);
  }
  return errors;
}

export function validateRust(content) {
  const rustupRustfmt = path.join(accountHome(), ".cargo", "bin", "rustfmt");
  const executables = new Set([process.env.RUSTFMT_BIN, ...onPath(["rustfmt"]), rustupRustfmt].filter(exists));
  const includedExpression = `fn wrapped() { let _ =\n${content}\n;}`;
  const readings = [...RUST_EDITIONS.map((edition) => [edition, content]), ["2021", includedExpression]];
  for (const executable of executables) {
    const errors = rustSyntaxErrors(executable, readings);
    if (!errors) continue;
    if (errors.length === 0) return null;
    const [, problem, line, column] = errors[0];
    return { where: loc(line, column), why: `invalid Rust: ${problem}`, fix: "Check near the reported position for a missing semicolon, brace, parenthesis, quote, or expression." };
  }
  return null;
}
