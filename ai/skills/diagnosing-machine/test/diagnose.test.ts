import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

const SYSTEM_SCRIPT = path.join(import.meta.dirname, "..", "system.ts");
const NETWORK_SCRIPT = path.join(import.meta.dirname, "..", "network.ts");

function detectHostPlatform(): string {
  const execution = spawnSync("uname", ["-s"], { encoding: "utf8" });
  return execution.status === 0 && execution.stdout ? execution.stdout.trim().toLowerCase() : "unknown";
}

function runScript(
  scriptPath: string,
  extraEnvironment: Record<string, string> = {},
): { exitCode: number | null; output: string } {
  const execution = spawnSync("node", [scriptPath], {
    encoding: "utf8",
    env: { ...process.env, ...extraEnvironment },
  });
  return {
    exitCode: execution.status,
    output: `${execution.stdout ?? ""}${execution.stderr ?? ""}`,
  };
}

test("system.ts runs directly and through a symlink and reports metrics or skips on non-Linux", () => {
  const expectedPattern = detectHostPlatform() === "linux"
    ? /=== MEMORY \/ ZRAM \/ SWAP ===/
    : /skipped: linux only/;
  const direct = runScript(SYSTEM_SCRIPT);
  assert.equal(direct.exitCode, 0, direct.output);
  assert.match(direct.output, expectedPattern);

  const tempDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "diagnosing-machine-"));
  try {
    const symlinkPath = path.join(tempDirectory, "system-link.ts");
    const linkRun = spawnSync("ln", ["-s", SYSTEM_SCRIPT, symlinkPath], { encoding: "utf8" });
    assert.equal(linkRun.status, 0);
    const viaSymlink = runScript(symlinkPath);
    assert.equal(viaSymlink.exitCode, 0, viaSymlink.output);
    assert.match(viaSymlink.output, expectedPattern);
  } finally {
    fs.rmSync(tempDirectory, { recursive: true, force: true });
  }
});

test("network.ts runs cleanly and reports sandbox/host rates on Linux or skips on non-Linux", () => {
  const expectedPattern = detectHostPlatform() === "linux"
    ? /NOTE sandboxed:|=== INTERFACE RATES/
    : /skipped: linux only/;
  const networkRun = runScript(NETWORK_SCRIPT);
  assert.equal(networkRun.exitCode, 0, networkRun.output);
  assert.match(networkRun.output, expectedPattern);
});

test("both scripts exit 0 with a skip message on non-Linux hosts", () => {
  const tempDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "diagnosing-machine-darwin-"));
  try {
    const fakeUname = path.join(tempDirectory, "uname");
    fs.writeFileSync(fakeUname, "#!/usr/bin/env bash\necho Darwin\n", "utf8");
    fs.chmodSync(fakeUname, 0o755);
    const darwinPath = `${tempDirectory}:${process.env.PATH ?? ""}`;

    const systemRun = runScript(SYSTEM_SCRIPT, { PATH: darwinPath });
    assert.equal(systemRun.exitCode, 0, systemRun.output);
    assert.match(systemRun.output, /skipped: linux only \(current platform: darwin\)/);

    const networkRun = runScript(NETWORK_SCRIPT, { PATH: darwinPath });
    assert.equal(networkRun.exitCode, 0, networkRun.output);
    assert.match(networkRun.output, /skipped: linux only \(current platform: darwin\)/);
  } finally {
    fs.rmSync(tempDirectory, { recursive: true, force: true });
  }
});
