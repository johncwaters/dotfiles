#!/usr/bin/env node
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const readline = require('node:readline');
const argumentsPassed = process.argv.slice(2);
fs.appendFileSync(process.env.CODEX_MCP_COMMAND_LOG, `${JSON.stringify(argumentsPassed)}\n`);
const codexHome = process.env.CODEX_HOME || path.join(process.env.HOME, '.codex');
const hooksPath = path.join(codexHome, 'hooks.json');
const trustRecordPath = path.join(codexHome, 'stub-hook-trust.json');
const mcpServersPath = path.join(codexHome, 'stub-mcp-servers.json');
const eventKeys = { SessionStart: 'session_start', SessionEnd: 'session_end', PreToolUse: 'pre_tool_use', PostToolUse: 'post_tool_use', Stop: 'stop' };

function readJsonRecord(recordPath) {
  return fs.existsSync(recordPath) ? JSON.parse(fs.readFileSync(recordPath, 'utf8')) : {};
}

function applyEdit(edit) {
  if (edit.keyPath === 'hooks.state') {
    const trustRecord = readJsonRecord(trustRecordPath);
    for (const [key, state] of Object.entries(edit.value)) trustRecord[key] = state.trusted_hash;
    fs.writeFileSync(trustRecordPath, JSON.stringify(trustRecord));
    return;
  }
  const serverName = edit.keyPath.slice('mcp_servers.'.length);
  const mcpServers = readJsonRecord(mcpServersPath);
  if (edit.value === null) delete mcpServers[serverName];
  if (edit.value !== null) mcpServers[serverName] = edit.value;
  fs.writeFileSync(mcpServersPath, JSON.stringify(mcpServers));
}

function listedHooks() {
  const trustRecord = readJsonRecord(trustRecordPath);
  const events = JSON.parse(fs.readFileSync(hooksPath, 'utf8')).hooks;
  return Object.entries(events).flatMap(([eventName, groups]) => groups.flatMap((group, groupIndex) => group.hooks.map((handler, handlerIndex) => {
    const key = `${hooksPath}:${eventKeys[eventName]}:${groupIndex}:${handlerIndex}`;
    const currentHash = `sha256:${crypto.createHash('sha256').update(JSON.stringify([eventName, group.matcher ?? null, handler])).digest('hex')}`;
    const trustStatus = trustRecord[key] === currentHash ? 'trusted' : 'untrusted';
    return { key, command: handler.command, source: 'user', sourcePath: hooksPath, currentHash, trustStatus };
  })));
}

function answer(message) {
  if (message.method === 'initialize') return {};
  if (message.method === 'hooks/list') return { data: [{ cwd: message.params.cwds[0], hooks: listedHooks() }] };
  if (message.method === 'config/read') return { config: {}, origins: {}, layers: [{ name: { type: 'user' }, config: { mcp_servers: readJsonRecord(mcpServersPath) } }] };
  if (message.method !== 'config/batchWrite') return null;
  for (const edit of message.params.edits) applyEdit(edit);
  return { status: 'ok' };
}

if (argumentsPassed[0] !== 'app-server') process.exit(1);
if (fs.existsSync(path.join(process.env.HOME, '.fail-codex-app-server'))) process.exit(1);
readline.createInterface({ input: process.stdin }).on('line', (line) => {
  const message = JSON.parse(line);
  if (message.id === undefined) return;
  process.stdout.write(`${JSON.stringify({ jsonrpc: '2.0', id: message.id, result: answer(message) })}\n`);
});
