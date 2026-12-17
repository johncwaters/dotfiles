import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";

const [hooksPath, ownedCommandsPath] = process.argv.slice(2);
const APP_SERVER_DEADLINE_MS = 30000;

const ownedCommands = new Set(JSON.parse(fs.readFileSync(ownedCommandsPath, "utf8")));
const resolvedHooksPath = fs.realpathSync(hooksPath);
const appServer = spawn("codex", ["app-server"], {
  cwd: os.tmpdir(),
  env: { ...process.env, CODEX_HOME: path.dirname(resolvedHooksPath) },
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

await request("initialize", { clientInfo: { name: "dotfiles", version: "1" } });
appServer.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "initialized" })}\n`);
const inventory = await request("hooks/list", { cwds: [os.tmpdir()] });
const listedHooks = (inventory?.data ?? []).flatMap((entry) => entry.hooks ?? []);
const isListedFromHooksFile = (hook) => typeof hook.sourcePath === "string" && fs.existsSync(hook.sourcePath) && fs.realpathSync(hook.sourcePath) === resolvedHooksPath;
const ownedListedHooks = listedHooks.filter((hook) => hook.source === "user" && isListedFromHooksFile(hook) && ownedCommands.has(hook.command));
if (ownedCommands.size > 0 && ownedListedHooks.length === 0) fail(`codex app-server listed none of the hooks rendered into ${hooksPath}`);
const untrustedOwnedHooks = ownedListedHooks.filter((hook) => hook.trustStatus !== "trusted");
if (untrustedOwnedHooks.length > 0) {
  const trustByKey = Object.fromEntries(untrustedOwnedHooks.map((hook) => [hook.key, { trusted_hash: hook.currentHash }]));
  await request("config/batchWrite", {
    edits: [{ keyPath: "hooks.state", value: trustByKey, mergeStrategy: "upsert" }],
    filePath: null,
    expectedVersion: null,
    reloadUserConfig: true,
  });
}
clearTimeout(deadline);
appServer.kill();
process.stdout.write(`${untrustedOwnedHooks.length}\n`);
