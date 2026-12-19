import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { nearestExistingDirectory } from "./hook-io.mjs";

const SAFE_READ_SETTINGS = ["core.fsmonitor=false", "core.hooksPath=/dev/null", "hook.post-index-change.enabled=false", "safe.bareRepository=explicit"]
  .flatMap((setting) => ["-c", setting]);
const MAX_GIT_OUTPUT_BYTES = 64 * 1024 * 1024;

function realDirectoryOf(directory) {
  try {
    return fs.realpathSync(directory);
  } catch {
    return path.resolve(directory);
  }
}

function isShapedLikeGitDirectory(directory) {
  const hasEntry = (entryName) => fs.lstatSync(path.join(directory, entryName), { throwIfNoEntry: false }) !== undefined;
  return hasEntry("HEAD") && (hasEntry("commondir") || (hasEntry("objects") && hasEntry("refs")));
}

function locateRepository(directory) {
  let workingDirectory = directory;
  let bareRepository = null;
  let candidate = realDirectoryOf(directory);
  while (path.basename(candidate) !== ".git") {
    if (fs.existsSync(path.join(candidate, ".git"))) return { workingDirectory, bareRepository: null };
    const parentDirectory = path.dirname(candidate);
    if (parentDirectory === candidate) return { workingDirectory: directory, bareRepository };
    if (isShapedLikeGitDirectory(candidate)) {
      workingDirectory = parentDirectory;
      bareRepository ??= candidate;
    }
    candidate = parentDirectory;
  }
  return { workingDirectory: directory, bareRepository: null };
}

export function directoryOutsidePlantedRepository(directory) {
  return locateRepository(directory).workingDirectory;
}

export function runGit(directory, gitArguments, spawnOptions = {}) {
  const { workingDirectory, bareRepository } = locateRepository(directory);
  const repositoryArguments = bareRepository === null ? [] : [`--git-dir=${bareRepository}`];
  return spawnSync("git", [...SAFE_READ_SETTINGS, ...repositoryArguments, ...gitArguments], {
    encoding: "utf8",
    maxBuffer: MAX_GIT_OUTPUT_BYTES,
    killSignal: "SIGKILL",
    ...spawnOptions,
    cwd: workingDirectory,
    env: { ...(spawnOptions.env ?? process.env), GIT_NO_LAZY_FETCH: "1" },
  });
}

export function readGitOutput(directory, gitArguments, spawnOptions) {
  const gitRun = runGit(directory, gitArguments, spawnOptions);
  if (gitRun.status !== 0) throw new Error(`git ${gitArguments[0]} failed: ${gitRun.stderr?.trim() || gitRun.error?.message}`);
  return gitRun.stdout;
}

export function isInsideGitWorktree(filePath) {
  const gitProbe = runGit(nearestExistingDirectory(filePath), ["rev-parse", "--is-inside-work-tree"], { timeout: 2000 });
  return gitProbe.status === 0 && gitProbe.stdout.trim() === "true";
}

function gitProbeSucceeds(repositoryDirectory, gitArguments) {
  return runGit(repositoryDirectory, gitArguments, { timeout: 2000 }).status === 0;
}

export function hasMergeInProgress(repositoryDirectory) {
  const hasMergeHead = gitProbeSucceeds(repositoryDirectory, ["rev-parse", "--verify", "--quiet", "MERGE_HEAD^{commit}"]);
  return hasMergeHead && !gitProbeSucceeds(repositoryDirectory, ["merge-base", "--is-ancestor", "MERGE_HEAD", "HEAD"]);
}

export function isGitIgnored(filePath) {
  return gitProbeSucceeds(nearestExistingDirectory(filePath), ["check-ignore", "-q", filePath]);
}
