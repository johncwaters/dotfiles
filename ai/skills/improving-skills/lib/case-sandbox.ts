import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import path from "node:path";

const HIDDEN_DIRECTORIES = ["/home", "/root", "/run", "/tmp"];
const NODE_PATH = "/tmp/bin/node";
const MAX_OUTPUT_BYTES = 256 * 1024 * 1024;

export function runInSandbox(directory: string, command: string[], timeoutMs: number): SpawnSyncReturns<string> {
  return spawnSync("bwrap", [
    "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", ...HIDDEN_DIRECTORIES.flatMap((hidden) => ["--tmpfs", hidden]),
    "--ro-bind", process.execPath, NODE_PATH, "--dir", "/tmp/copy", "--bind", directory, "/tmp/copy", "--chdir", "/tmp/copy", "--unshare-all", "--die-with-parent", "--new-session",
    "--clearenv", "--setenv", "PATH", `${path.dirname(NODE_PATH)}:/usr/local/bin:/usr/bin:/bin`, "--setenv", "HOME", "/tmp", ...command,
  ], { encoding: "utf8", timeout: timeoutMs, killSignal: "SIGKILL", maxBuffer: MAX_OUTPUT_BYTES });
}
