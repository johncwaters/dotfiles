import { spawn } from "node:child_process";
import os from "node:os";
import readline from "node:readline";

const APP_SERVER_DEADLINE_MS = 30000;

export async function openCodexAppServer(codexHome) {
  const appServer = spawn("codex", ["app-server"], {
    cwd: os.tmpdir(),
    env: { ...process.env, CODEX_HOME: codexHome },
    stdio: ["pipe", "pipe", "ignore"],
  });
  const responseHandlers = new Map();
  let nextRequestId = 1;

  function fail(reason) {
    process.stderr.write(`${reason}\n`);
    appServer.kill();
    process.exit(1);
  }

  const deadline = setTimeout(() => fail("codex app-server did not answer in time"), APP_SERVER_DEADLINE_MS);
  appServer.on("error", (error) => fail(`codex app-server could not start: ${error.message}`));
  appServer.on("exit", (exitCode) => {
    if (responseHandlers.size > 0) fail(`codex app-server exited with ${exitCode}`);
  });
  readline.createInterface({ input: appServer.stdout }).on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    const handleResponse = responseHandlers.get(message.id);
    if (!handleResponse) return;
    responseHandlers.delete(message.id);
    handleResponse(message);
  });

  function request(method, params) {
    return new Promise((resolve) => {
      const requestId = nextRequestId++;
      responseHandlers.set(requestId, (message) => {
        if (message.error) fail(`${method} failed: ${message.error.message ?? JSON.stringify(message.error)}`);
        resolve(message.result);
      });
      appServer.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id: requestId, method, params })}\n`);
    });
  }

  function writeUserConfig(edits) {
    return request("config/batchWrite", { edits, filePath: null, expectedVersion: null, reloadUserConfig: true });
  }

  function close() {
    clearTimeout(deadline);
    appServer.kill();
  }

  await request("initialize", { clientInfo: { name: "dotfiles", version: "1" } });
  appServer.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "initialized" })}\n`);
  return { request, writeUserConfig, fail, close };
}
