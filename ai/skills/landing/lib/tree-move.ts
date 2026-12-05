import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import type { Git } from "./git.ts";

export type TreeMove =
  | { outcome: "moved"; warning: string | null }
  | { outcome: "ignoredFilesInTheWay"; files: string[] }
  | { outcome: "failed"; failureText: string };

type WrittenEntry = { relativePath: string; mode: string; oid: string };

const ABSENT_MODE = "000000";
const SUBMODULE_MODE = "160000";
const SYMLINK_MODE = "120000";
const PATHS_PER_LISTING = 512;
const CARRIED_EDITS_WARNING = "uncommitted changes outside the stamped paths were carried onto the promoted branch and left unstaged";

export function listIgnoredFilesInTheWay(git: Git, worktreeOrSubdirectory: string, target: string): string[] | null {
  try {
    return listIgnoredFilesInTheWayOrThrow(git, worktreeOrSubdirectory, target);
  } catch {
    return null;
  }
}

function listIgnoredFilesInTheWayOrThrow(git: Git, worktreeOrSubdirectory: string, target: string): string[] | null {
  const topLevel = git.run(["rev-parse", "--show-toplevel"], { cwd: worktreeOrSubdirectory });
  if (topLevel.code !== 0) {
    return null;
  }
  const worktree = topLevel.stdout.trim();
  const diff = git.run(["diff", "--raw", "-z", "--no-renames", "--no-abbrev", "HEAD", target, "--"], { cwd: worktree });
  if (diff.code !== 0) {
    return null;
  }
  const writtenEntries = parseWrittenEntries(diff.stdout);
  const pathsInTheWay = new Set<string>();
  const filesToCompare = new Map<string, WrittenEntry>();
  const parentsChecked = new Set<string>();
  for (const entry of writtenEntries) {
    for (const parent of parentDirectories(entry.relativePath)) {
      if (parentsChecked.has(parent)) {
        continue;
      }
      parentsChecked.add(parent);
      const parentStats = lstatOrNull(path.join(worktree, parent));
      if (parentStats !== null && !parentStats.isDirectory()) {
        pathsInTheWay.add(parent);
      }
    }
    const stats = lstatOrNull(path.join(worktree, entry.relativePath));
    const isGitlink = entry.mode === SUBMODULE_MODE;
    if (stats === null || (isGitlink && stats.isDirectory())) {
      continue;
    }
    if (!stats.isDirectory() && !isGitlink) {
      filesToCompare.set(entry.relativePath, entry);
    }
    pathsInTheWay.add(entry.relativePath);
  }
  const ignoredPaths = listIgnoredUnder(git, worktree, [...pathsInTheWay]);
  if (ignoredPaths === null) {
    return null;
  }
  const ignoredFilesToCompare = ignoredPaths.filter((ignoredPath) => filesToCompare.has(ignoredPath));
  const unchangedFiles = filesHoldingTargetContent(git, worktree, ignoredFilesToCompare, filesToCompare);
  if (unchangedFiles === null) {
    return null;
  }
  return ignoredPaths
    .filter((ignoredPath) => !unchangedFiles.has(ignoredPath))
    .map((ignoredPath) => path.join(worktree, ignoredPath));
}

export function fastForwardCheckedOutTree(git: Git, worktree: string, target: string): TreeMove {
  const refusal = refusalBeforeMove(git, worktree, target);
  if (refusal !== null) {
    return refusal;
  }
  const merge = git.run(["merge", "--ff-only", target], { cwd: worktree });
  if (merge.code !== 0) {
    return { outcome: "failed", failureText: (merge.stderr || merge.stdout).trim() };
  }
  return { outcome: "moved", warning: null };
}

export function resetCheckedOutTree(git: Git, worktree: string, target: string): TreeMove {
  const refusal = refusalBeforeMove(git, worktree, target);
  if (refusal !== null) {
    return refusal;
  }
  const reset = git.run(["reset", "-q", "--keep", target], { cwd: worktree });
  if (reset.code !== 0) {
    return { outcome: "failed", failureText: (reset.stderr || reset.stdout).trim() };
  }
  return { outcome: "moved", warning: null };
}

export function moveCurrentTreeCarryingEdits(git: Git, target: string, featureTip: string): TreeMove {
  const refusal = refusalBeforeMove(git, git.repo, target);
  if (refusal !== null) {
    return refusal;
  }
  const reset = git.run(["reset", "--keep", target]);
  if (reset.code === 0) {
    return { outcome: "moved", warning: null };
  }
  const carryWarning = carryUncommittedOnto(git, target, featureTip);
  if (carryWarning === null) {
    return { outcome: "failed", failureText: (reset.stderr || reset.stdout || "unknown error").trim() };
  }
  return { outcome: "moved", warning: carryWarning };
}

function refusalBeforeMove(git: Git, worktree: string, target: string): TreeMove | null {
  const files = listIgnoredFilesInTheWay(git, worktree, target);
  if (files === null) {
    return { outcome: "failed", failureText: `could not list the ignored files a move of ${worktree} to ${target} would overwrite` };
  }
  if (files.length > 0) {
    return { outcome: "ignoredFilesInTheWay", files };
  }
  return null;
}

function carryUncommittedOnto(git: Git, rebasedTip: string, featureTip: string): string | null {
  const scratchDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "commit-skill-snapshot-"));
  try {
    return carryUncommittedWith(git, rebasedTip, featureTip, path.join(scratchDirectory, "index"));
  } finally {
    fs.rmSync(scratchDirectory, { recursive: true, force: true });
  }
}

function carryUncommittedWith(git: Git, rebasedTip: string, featureTip: string, scratchIndexPath: string): string | null {
  const uncommittedTree = git.workingTreeOid(scratchIndexPath);
  if (uncommittedTree === null) {
    return null;
  }
  const snapshot = git.commitTree(uncommittedTree, featureTip, "land.ts uncommitted snapshot");
  if (snapshot === null) {
    return null;
  }
  const rebasedTree = git.treeOid(rebasedTip);
  const rebasedOverFeature = rebasedTree === null ? null : git.commitTree(rebasedTree, featureTip, "land.ts rebased tree over the feature tip");
  if (rebasedOverFeature === null) {
    return null;
  }
  const merged = git.mergeTree(rebasedOverFeature, snapshot);
  if (merged.code !== 0) {
    return null;
  }
  const mergedTree = (merged.stdout.split("\n")[0] ?? "").trim();
  const mainlineChangedPaths = git.changedPathsBetween(uncommittedTree, mergedTree);
  if (mainlineChangedPaths === null) {
    return null;
  }
  if (git.workingTreeOid(scratchIndexPath) !== uncommittedTree) {
    return null;
  }
  if (git.run(["reset", "--mixed", "-q", rebasedTip]).code !== 0) {
    return null;
  }
  if (mainlineChangedPaths.length === 0) {
    return CARRIED_EDITS_WARNING;
  }
  const restore = git.run(["restore", `--source=${mergedTree}`, "--worktree", "--no-overlay", "--pathspec-from-file=-", "--pathspec-file-nul"], {
    input: mainlineChangedPaths.map((changedPath) => `${changedPath}\0`).join(""),
  });
  if (restore.code !== 0) {
    return `the branch moved to ${rebasedTip} but mainline's changes to uncommitted files were not written; the uncommitted snapshot is ${snapshot}`;
  }
  return CARRIED_EDITS_WARNING;
}

function parseWrittenEntries(rawDiff: string): WrittenEntry[] {
  const fields = rawDiff.split("\0");
  const writtenEntries: WrittenEntry[] = [];
  for (let index = 0; index + 1 < fields.length; index += 2) {
    const [, destinationMode = ABSENT_MODE, , destinationOid = ""] = (fields[index] ?? "").split(" ");
    const relativePath = fields[index + 1] ?? "";
    if (relativePath === "" || destinationMode === ABSENT_MODE) {
      continue;
    }
    writtenEntries.push({ relativePath, mode: destinationMode, oid: destinationOid });
  }
  return writtenEntries;
}

function parentDirectories(relativePath: string): string[] {
  const segments = relativePath.split("/");
  return segments.slice(0, -1).map((_, depth) => segments.slice(0, depth + 1).join("/"));
}

function lstatOrNull(absolutePath: string): fs.Stats | null {
  try {
    return fs.lstatSync(absolutePath);
  } catch (error) {
    const code = typeof error === "object" && error !== null && "code" in error ? error.code : null;
    if (code === "ENOENT" || code === "ENOTDIR") {
      return null;
    }
    throw error;
  }
}

function listIgnoredUnder(git: Git, worktree: string, relativePaths: string[]): string[] | null {
  const ignoredPaths: string[] = [];
  for (let start = 0; start < relativePaths.length; start += PATHS_PER_LISTING) {
    const listing = git.run(
      ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", ...relativePaths.slice(start, start + PATHS_PER_LISTING)],
      { cwd: worktree, env: { GIT_LITERAL_PATHSPECS: "1" } },
    );
    if (listing.code !== 0) {
      return null;
    }
    ignoredPaths.push(...listing.stdout.split("\0").filter(Boolean));
  }
  return [...new Set(ignoredPaths)];
}

function filesHoldingTargetContent(
  git: Git,
  worktree: string,
  relativePaths: string[],
  writtenEntryByPath: Map<string, WrittenEntry>,
): Set<string> | null {
  const unchangedFiles = new Set<string>();
  const regularFiles: string[] = [];
  for (const relativePath of relativePaths) {
    const entry = writtenEntryByPath.get(relativePath);
    const stats = lstatOrNull(path.join(worktree, relativePath));
    if (entry === undefined || stats === null) {
      continue;
    }
    const isTargetSymlink = entry.mode === SYMLINK_MODE;
    if (stats.isSymbolicLink() !== isTargetSymlink) {
      continue;
    }
    if (isTargetSymlink) {
      const blob = git.run(["cat-file", "blob", entry.oid], { cwd: worktree });
      if (blob.code === 0 && blob.stdout === fs.readlinkSync(path.join(worktree, relativePath))) {
        unchangedFiles.add(relativePath);
      }
      continue;
    }
    if (stats.isFile() && !relativePath.includes("\n") && !relativePath.startsWith('"')) {
      regularFiles.push(relativePath);
    }
  }
  if (regularFiles.length === 0) {
    return unchangedFiles;
  }
  const hashes = git.run(["hash-object", "--stdin-paths"], { cwd: worktree, input: regularFiles.map((filePath) => `${filePath}\n`).join("") });
  if (hashes.code !== 0) {
    return null;
  }
  const diskOids = hashes.stdout.split("\n");
  regularFiles.forEach((relativePath, index) => {
    if (diskOids[index] === writtenEntryByPath.get(relativePath)?.oid) {
      unchangedFiles.add(relativePath);
    }
  });
  return unchangedFiles;
}
