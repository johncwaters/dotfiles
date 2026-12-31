#!/usr/bin/env bash
piSettingsPath="$sandbox/.pi/agent/settings.json"
piSettingsMatch() {
  node -e 'const { isDeepStrictEqual } = require("node:util"); const read = (filePath) => JSON.parse(require("node:fs").readFileSync(filePath, "utf8")); process.exit(isDeepStrictEqual(read(process.argv[1]), { ...read(process.argv[2]), ...JSON.parse(process.argv[3]) }) ? 0 : 1)' \
    "$piSettingsPath" "$stagedRepo/ai/pi/settings.base.json" "$1"
}
rm -f "$piSettingsPath"
runTopicInstall "$stagedTopicDir" personal > /dev/null || true
check "a machine with no pi settings.json gets the declared default model" piSettingsMatch '{}'
printf '{"lastChangelogVersion":"1.12.0"}\n' > "$piSettingsPath"
runTopicInstall "$stagedTopicDir" personal > /dev/null || true
check "a pi settings.json with no model gains the declared one and keeps pi's own keys" \
  piSettingsMatch '{"lastChangelogVersion":"1.12.0"}'
savedPiChoice='{"defaultProvider":"openai","defaultModel":"saved-in-pi","defaultThinkingLevel":"low"}'
printf '%s' "$savedPiChoice" > "$piSettingsPath"
runTopicInstall "$stagedTopicDir" personal > /dev/null || true
check "a model saved in pi survives a converge, which leaves pi's own formatting alone" \
  test "$(< "$piSettingsPath")" == "$savedPiChoice"
printf '{"mcpServers":{"foreign":{"url":"https://unmanaged.invalid/mcp"}}}\n' > "$sandbox/.pi/agent/mcp.json"
piMcpServersMatch() {
  node -e 'const { isDeepStrictEqual } = require("node:util"); const { mcpServers } = JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8")); process.exit(isDeepStrictEqual(mcpServers, { foreign: { url: "https://unmanaged.invalid/mcp" }, ...JSON.parse(process.argv[2]) }) ? 0 : 1)' \
    "$sandbox/.pi/agent/mcp.json" "$1"
}
runTopicInstall "$stagedTopicDir" work > /dev/null || true
check "work pi mcp.json gains the declared servers and keeps hand-added ones" piMcpServersMatch "$workMcpServersFixture"
node -e 'const fs = require("node:fs"); const config = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); Object.assign(config.mcpServers.posthog, { enabled: false, exposure: "direct" }); fs.writeFileSync(process.argv[1], JSON.stringify(config))' "$sandbox/.pi/agent/mcp.json"
toggledPiMcpServers="$(node -e 'const servers = JSON.parse(process.argv[1]); Object.assign(servers.posthog, { enabled: false, exposure: "direct" }); process.stdout.write(JSON.stringify(servers))' "$workMcpServersFixture")"
runTopicInstall "$stagedTopicDir" work > /dev/null || true
check "a server disabled in pi stays disabled across a converge" piMcpServersMatch "$toggledPiMcpServers"
runTopicInstall "$stagedTopicDir" personal > /dev/null || true
check "personal pi mcp.json drops the work servers and keeps hand-added ones" piMcpServersMatch '{}'
check "pi's rendered rules end with a tool map whose workflow runner is installed" \
  bash -c '[[ "$(tail -n 1 "$1")" == "</pi_tools>" ]] && grep -qF "~/.claude/workflows/agy/codex-workflow.mjs" "$1" && [[ -f "$2/codex-workflow.mjs" ]]' _ "$sandbox/.pi/agent/AGENTS.md" "$sandbox/.claude/workflows/agy"
check "pi loads the hook bridge through a link to this repo" \
  bash -c '[[ "$(readlink -- "$1")" == "$2" && -f "$3" ]]' _ "$sandbox/.pi/agent/extensions/dotfiles-hooks.js" "$sandbox/.dotfiles/ai/pi/hook-bridge.mjs" "$stagedRepo/ai/pi/hook-bridge.mjs"
