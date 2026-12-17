import { openCodexAppServer } from "./codex-app-server.mjs";

const [action, codexHome, serverName, serverConfig] = process.argv.slice(2);
const SERVER_NAME_PATTERN = /^[\w-]+$/;

const appServer = await openCodexAppServer(codexHome);
if (action === "read") {
  const effectiveConfig = await appServer.request("config/read", { includeLayers: true });
  const userLayer = (effectiveConfig?.layers ?? []).find((layer) => layer.name?.type === "user");
  appServer.close();
  process.stdout.write(`${JSON.stringify({ mcpServers: userLayer?.config?.mcp_servers ?? {} })}\n`);
  process.exit(0);
}
if (action !== "write") appServer.fail(`unknown action ${action}`);
if (!SERVER_NAME_PATTERN.test(serverName ?? "")) appServer.fail(`MCP server name ${serverName} is not a plain TOML key`);
const serverValue = serverConfig ? JSON.parse(serverConfig) : null;
await appServer.writeUserConfig([{ keyPath: `mcp_servers.${serverName}`, value: serverValue, mergeStrategy: "replace" }]);
appServer.close();
