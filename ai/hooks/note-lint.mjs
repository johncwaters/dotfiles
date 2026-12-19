#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import { splitPatch } from "./agent-payload.mjs";
import { changedLineRanges, isWithinRanges } from "./check-finding-scope.mjs";
import { readGitOutput } from "./git-probes.mjs";
import { emitPostToolText, nearestExistingDirectory, readPayload } from "./hook-io.mjs";
import { isLintablePath, lintFindings } from "./lint-engines.mjs";
import { isPathOwned } from "./repo-ownership.mjs";

const MAX_NOTED_FINDINGS = 8;
const NOTE_TIMEOUT_MS = 5000;

function namedFilesOf({ tool_name: toolName, tool_input: toolInput }) {
  if (toolName === "apply_patch") return (splitPatch(toolInput?.command) ?? []).map(({ file_path: editedPath, sourcePath }) => ({ editedPath, sourcePath }));
  return typeof toolInput?.file_path === "string" ? [{ editedPath: toolInput.file_path, sourcePath: toolInput.file_path }] : [];
}

function repositoryRootOf(filePath) {
  try {
    return readGitOutput(path.dirname(filePath), ["rev-parse", "--show-toplevel"]).trim();
  } catch {
    return null;
  }
}

function realPathOf(filePath) {
  if (fs.existsSync(filePath)) return fs.realpathSync(filePath);
  const directory = nearestExistingDirectory(filePath);
  return path.join(fs.realpathSync(directory), path.relative(directory, filePath));
}

function editedFilesOf(payload) {
  const workingDirectory = payload.cwd || process.cwd();
  return namedFilesOf(payload)
    .map(({ editedPath, sourcePath }) => ({ editedPath: path.resolve(workingDirectory, editedPath), sourcePath: path.resolve(workingDirectory, sourcePath) }))
    .filter(({ editedPath }) => isLintablePath(editedPath) && fs.existsSync(editedPath))
    .map(({ editedPath, sourcePath }) => ({ editedPath: realPathOf(editedPath), sourcePath: realPathOf(sourcePath) }))
    .map((editedFile) => ({ ...editedFile, root: repositoryRootOf(editedFile.editedPath) }))
    .filter(({ root }) => root !== null)
    .map(({ root, editedPath, sourcePath }) => ({ root, filePath: path.relative(root, editedPath), sourcePath: path.relative(root, sourcePath) }));
}

function isCommitted(root, filePath) {
  try {
    readGitOutput(root, ["cat-file", "-e", `HEAD:${filePath}`]);
    return true;
  } catch {
    return false;
  }
}

function changedLineTest({ root, filePath, sourcePath }) {
  const committedPath = [filePath, sourcePath].find((candidate) => isCommitted(root, candidate));
  if (committedPath === undefined) return () => true;
  const ranges = changedLineRanges(root, filePath, [`HEAD:${committedPath}`])?.RIGHT ?? [];
  return (line) => isWithinRanges(ranges, line);
}

function findingsOnChangedLines(root, editedFiles) {
  const isChangedLineByFile = new Map(editedFiles.map((editedFile) => [editedFile.filePath, changedLineTest(editedFile)]));
  const { findings } = lintFindings({ root, files: [...isChangedLineByFile.keys()], isTypeAware: true, timeoutMs: NOTE_TIMEOUT_MS });
  return new Map(findings
    .filter((finding) => isChangedLineByFile.get(finding.path)?.(finding.line))
    .map((finding) => [`  ${finding.path}:${finding.line} ${finding.rule} ${finding.message.split("\n")[0]}`, finding]));
}

function noteFor(root, findingByText) {
  if (findingByText.size === 0) return "";
  const hiddenCount = findingByText.size - MAX_NOTED_FINDINGS;
  const notedPaths = new Set([...findingByText.values()].map((finding) => finding.path));
  const isOwned = [...notedPaths].some((notedPath) => isPathOwned(path.join(root, notedPath)));
  return [
    "Lint notes on the lines you changed; the edit is saved:",
    ...[...findingByText.keys()].slice(0, MAX_NOTED_FINDINGS),
    ...(hiddenCount > 0 ? [`  and ${hiddenCount} more`] : []),
    isOwned ? "The review stamp refuses the ones this change adds." : "Strong advice; this repo's own conventions win.",
  ].join("\n");
}

function noteOrNothing(root, editedFiles) {
  try {
    return noteFor(root, findingsOnChangedLines(root, editedFiles));
  } catch {
    return "";
  }
}

function main() {
  const payload = readPayload();
  if (!payload || payload.error) return;
  const editedFilesByRoot = Map.groupBy(editedFilesOf(payload), ({ root }) => root);
  const notes = [...editedFilesByRoot].map(([root, editedFiles]) => noteOrNothing(root, editedFiles));
  emitPostToolText(notes.filter(Boolean).join("\n\n"), payload);
}

try {
  main();
} catch {
  process.exit(0);
}
