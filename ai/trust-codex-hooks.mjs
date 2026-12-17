import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { openCodexAppServer } from "./codex-app-server.mjs";

const [hooksPath, ownedCommandsPath] = process.argv.slice(2);

const ownedCommands = new Set(JSON.parse(fs.readFileSync(ownedCommandsPath, "utf8")));
const resolvedHooksPath = fs.realpathSync(hooksPath);
const appServer = await openCodexAppServer(path.dirname(resolvedHooksPath));
const inventory = await appServer.request("hooks/list", { cwds: [os.tmpdir()] });
const listedHooks = (inventory?.data ?? []).flatMap((entry) => entry.hooks ?? []);
const isListedFromHooksFile = (hook) => typeof hook.sourcePath === "string" && fs.existsSync(hook.sourcePath) && fs.realpathSync(hook.sourcePath) === resolvedHooksPath;
const ownedListedHooks = listedHooks.filter((hook) => hook.source === "user" && isListedFromHooksFile(hook) && ownedCommands.has(hook.command));
if (ownedCommands.size > 0 && ownedListedHooks.length === 0) appServer.fail(`codex app-server listed none of the hooks rendered into ${hooksPath}`);
const untrustedOwnedHooks = ownedListedHooks.filter((hook) => hook.trustStatus !== "trusted");
if (untrustedOwnedHooks.length > 0) {
  const trustByKey = Object.fromEntries(untrustedOwnedHooks.map((hook) => [hook.key, { trusted_hash: hook.currentHash }]));
  await appServer.writeUserConfig([{ keyPath: "hooks.state", value: trustByKey, mergeStrategy: "upsert" }]);
}
appServer.close();
process.stdout.write(`${untrustedOwnedHooks.length}\n`);
