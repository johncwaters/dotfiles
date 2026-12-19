import { spawnSync } from "node:child_process";
import { WITHOUT_FILE_WATCH_COMMAND } from "./check-finding-scope.mjs";
import { nearestExistingDirectory } from "./hook-io.mjs";

export function isInsideGitWorktree(filePath) {
  const gitProbe = spawnSync("git", ["-C", nearestExistingDirectory(filePath), "rev-parse", "--is-inside-work-tree"], {
    encoding: "utf8",
    timeout: 2000,
    killSignal: "SIGKILL",
    stdio: ["ignore", "pipe", "ignore"],
  });
  return gitProbe.status === 0 && gitProbe.stdout.trim() === "true";
}

function gitProbeSucceeds(repositoryDirectory, gitArguments) {
  const gitProbe = spawnSync("git", ["-C", repositoryDirectory, ...gitArguments], { timeout: 2000, killSignal: "SIGKILL", stdio: "ignore" });
  return gitProbe.status === 0;
}

export function hasMergeInProgress(repositoryDirectory) {
  const hasMergeHead = gitProbeSucceeds(repositoryDirectory, ["rev-parse", "--verify", "--quiet", "MERGE_HEAD^{commit}"]);
  return hasMergeHead && !gitProbeSucceeds(repositoryDirectory, ["merge-base", "--is-ancestor", "MERGE_HEAD", "HEAD"]);
}

export function isGitIgnored(filePath) {
  const ignoreProbe = spawnSync("git", [...WITHOUT_FILE_WATCH_COMMAND, "-C", nearestExistingDirectory(filePath), "check-ignore", "-q", filePath], { timeout: 2000, killSignal: "SIGKILL" });
  return ignoreProbe.status === 0;
}
