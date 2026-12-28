import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const HIDDEN_DIRECTORIES = ["/home", "/root", "/run", "/tmp"];
const NODE_PATH = "/tmp/bin/node";
const MAX_OUTPUT_BYTES = 256 * 1024 * 1024;
const IS_MAC = process.platform === "darwin";

export const SANDBOX_ERROR_PREFIX = IS_MAC ? "sandbox-exec: " : "bwrap: ";
export const SANDBOX_NAME = IS_MAC ? "sandbox-exec" : "bubblewrap";

const macProfile = (statablePathCount: number): string => [
  "(version 1)",
  "(allow default)",
  "(deny network*)",
  "(deny mach-lookup)",
  '(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))',
  "(deny signal process-info*)",
  "(allow signal process-info* (target same-sandbox))",
  "(deny syscall-unix (syscall-number SYS_setsid SYS_setpgid))",
  '(deny file-read* file-write* (subpath "/Users") (subpath (param "USER_HOME")) (subpath "/private/tmp") (subpath "/private/var/folders"))',
  '(deny file-write* (subpath "/"))',
  `(allow file-read-metadata ${Array.from({ length: statablePathCount }, (_, index) => `(literal (param "A${index}"))`).join(" ")})`,
  '(allow file-read* (subpath (param "NODE")))',
  '(allow file-read* file-write* (subpath (param "COPY")) (subpath (param "HOME")))',
  '(allow file-write* (regex #"^/dev/"))',
].join("\n");

const GROUP_REAPER = [
  "{ read -r _ <&3; kill -KILL 0; } </dev/null >/dev/null 2>&1 &",
  `ulimit -f ${MAX_OUTPUT_BYTES / 1024}`,
  '"$@" 3<&-',
  'printf "%s" "$?" >&3',
  "kill -KILL 0",
].join("\n");

const GONE_OR_ONLY_ZOMBIES = new Set(["ESRCH", "EPERM"]);

const foldersAlong = (folder: string): string[] => folder.split("/").map((_, index, parts) => parts.slice(0, index + 1).join("/") || "/");

function killUnlessGone(target: number): void {
  try {
    process.kill(target, "SIGKILL");
  } catch (error) {
    if (!GONE_OR_ONLY_ZOMBIES.has((error as { code?: string }).code ?? "")) throw error;
  }
}

function killLeftovers(caseDirectories: string[], outputPaths: string[]): void {
  const leftovers = spawnSync("/usr/sbin/lsof", ["-t", ...caseDirectories.flatMap((caseDirectory) => ["+d", caseDirectory]), "--", ...outputPaths], { encoding: "utf8" });
  if (leftovers.error) throw leftovers.error;
  const leftoverPids = leftovers.stdout.split("\n").filter(Boolean).map(Number);
  for (const leftoverPid of leftoverPids.filter((pid) => pid !== process.pid)) killUnlessGone(leftoverPid);
}

function runInMacSandbox(directory: string, command: string[], timeoutMs: number): SpawnSyncReturns<string> {
  const scratch = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "case-"));
  const home = path.join(scratch, "home");
  fs.mkdirSync(home);
  const stdoutPath = path.join(scratch, "stdout");
  const stderrPath = path.join(scratch, "stderr");
  try {
    const copy = fs.realpathSync(directory);
    const nodeBinary = fs.realpathSync(process.execPath);
    const places = { COPY: copy, HOME: home, NODE: path.dirname(path.dirname(nodeBinary)), USER_HOME: fs.realpathSync(os.userInfo().homedir) };
    const statablePaths = [...new Set([copy, home, places.NODE].flatMap(foldersAlong)), stdoutPath, stderrPath];
    const params = [...Object.entries(places), ...statablePaths.map((statablePath, index) => [`A${index}`, statablePath])].flatMap(([name, value]) => ["-D", `${name}=${value}`]);
    const outputFiles = [stdoutPath, stderrPath].map((outputPath) => fs.openSync(outputPath, "w"));
    const run = spawnSync("/usr/bin/sandbox-exec", [...params, "-p", macProfile(statablePaths.length), "/bin/bash", "-c", GROUP_REAPER, "case-group", ...command], {
      cwd: copy, encoding: "utf8", timeout: timeoutMs, killSignal: "SIGKILL", maxBuffer: MAX_OUTPUT_BYTES, detached: true, stdio: ["pipe", ...outputFiles, "pipe"],
      env: { PATH: `${path.dirname(nodeBinary)}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin`, HOME: home, TMPDIR: home, xcrun_db: path.join(home, "xcrun_db") },
    });
    outputFiles.forEach((outputFile) => fs.closeSync(outputFile));
    if (run.pid > 0) killUnlessGone(-run.pid);
    killLeftovers([copy, home], [stdoutPath, stderrPath]);
    const stdout = fs.readFileSync(stdoutPath, "utf8");
    const stderr = fs.readFileSync(stderrPath, "utf8");
    const statusPipe = run.output?.[3] ?? null;
    const reportedStatus = /^\d+$/.exec(String(statusPipe ?? ""));
    const outcome = reportedStatus ? { status: Number(reportedStatus[0]), signal: null } : {};
    return { ...run, ...outcome, stdout, stderr, output: [null, stdout, stderr, statusPipe] };
  } finally {
    spawnSync("chmod", ["-R", "u+rwX", scratch], { encoding: "utf8" });
    fs.rmSync(scratch, { recursive: true, force: true });
  }
}

export function runInSandbox(directory: string, command: string[], timeoutMs: number): SpawnSyncReturns<string> {
  if (IS_MAC) return runInMacSandbox(directory, command, timeoutMs);
  return spawnSync("bwrap", [
    "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", ...HIDDEN_DIRECTORIES.flatMap((hidden) => ["--tmpfs", hidden]),
    "--ro-bind", process.execPath, NODE_PATH, "--dir", "/tmp/copy", "--bind", directory, "/tmp/copy", "--chdir", "/tmp/copy", "--unshare-all", "--die-with-parent", "--new-session",
    "--clearenv", "--setenv", "PATH", `${path.dirname(NODE_PATH)}:/usr/local/bin:/usr/bin:/bin`, "--setenv", "HOME", "/tmp", "--setenv", "TMPDIR", "/tmp", ...command,
  ], { encoding: "utf8", timeout: timeoutMs, killSignal: "SIGKILL", maxBuffer: MAX_OUTPUT_BYTES });
}
