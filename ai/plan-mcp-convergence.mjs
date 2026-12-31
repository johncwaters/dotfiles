import fs from 'node:fs';
import { isDeepStrictEqual } from 'node:util';

function serversIn(runtimePath) {
  try {
    return JSON.parse(fs.readFileSync(runtimePath, 'utf8'))?.mcpServers ?? {};
  } catch {
    const serversOfMissingOrUnparseableFile = {};
    return serversOfMissingOrUnparseableFile;
  }
}

const [declarationPath, runtimePath, managedNames, runtimeShape] = process.argv.slice(2);
const declaredServers = fs.existsSync(declarationPath)
  ? JSON.parse(fs.readFileSync(declarationPath, 'utf8')) : {};
if (!declaredServers || typeof declaredServers !== 'object' || Array.isArray(declaredServers)) process.exit(1);
let currentServers = serversIn(runtimePath);
if (!currentServers || typeof currentServers !== 'object' || Array.isArray(currentServers)) currentServers = {};
const managedNameSet = new Set(managedNames.split('\n').filter(Boolean));
const serverNames = new Set([...managedNameSet, ...Object.keys(declaredServers)]);
function agyServerConfig({ type, url, ...serverConfig }, currentConfig) {
  if (type === 'sse') return undefined;
  const transportConfig = url === undefined ? serverConfig : { serverUrl: url, ...serverConfig };
  if (currentConfig === undefined) return { ...transportConfig, disabled: false };
  const hasDisabledToggle = Boolean(currentConfig) && typeof currentConfig === 'object' && Object.hasOwn(currentConfig, 'disabled');
  return hasDisabledToggle ? { ...transportConfig, disabled: currentConfig.disabled } : transportConfig;
}
function settingsBesideTransport(currentConfig, transportKeys) {
  const isCurrentConfigObject = Boolean(currentConfig) && typeof currentConfig === 'object' && !Array.isArray(currentConfig);
  return isCurrentConfigObject ? Object.fromEntries(Object.entries(currentConfig).filter(([key]) => !transportKeys.has(key))) : {};
}
const CODEX_TRANSPORT_KEYS = new Set(['url', 'http_headers', 'env_http_headers', 'bearer_token_env_var', 'command', 'args', 'env', 'cwd']);
function codexServerConfig({ type, headers, ...serverConfig }, currentConfig) {
  if (type === 'sse') return undefined;
  if (Object.values(headers ?? {}).some(headerValue => String(headerValue).includes('${'))) return undefined;
  const transportConfig = headers === undefined ? serverConfig : { ...serverConfig, http_headers: headers };
  return { ...transportConfig, ...settingsBesideTransport(currentConfig, CODEX_TRANSPORT_KEYS) };
}
const PI_TRANSPORT_KEYS = new Set(['type', 'url', 'headers', 'command', 'args', 'env', 'cwd']);
function piServerConfig(declaredConfig, currentConfig) {
  if (declaredConfig.type === 'sse') return undefined;
  return { ...declaredConfig, ...settingsBesideTransport(currentConfig, PI_TRANSPORT_KEYS) };
}
const runtimeServerConfigByShape = { agy: agyServerConfig, codex: codexServerConfig, pi: piServerConfig };
const plan = [];
for (const serverName of serverNames) {
  if (!serverName || /[\t\r\n]/.test(serverName)) process.exit(1);
  const isDeclared = Object.hasOwn(declaredServers, serverName);
  const isPresent = Object.hasOwn(currentServers, serverName);
  if (!isDeclared) {
    plan.push([serverName, isPresent ? 'remove' : 'forget', '']);
    continue;
  }
  const declaredConfig = declaredServers[serverName];
  if (!declaredConfig || typeof declaredConfig !== 'object' || Array.isArray(declaredConfig)) process.exit(1);
  const toRuntimeConfig = runtimeServerConfigByShape[runtimeShape] ?? (config => config);
  const serverConfig = toRuntimeConfig(declaredConfig, isPresent ? currentServers[serverName] : undefined);
  if (serverConfig === undefined) {
    if (isPresent && managedNameSet.has(serverName)) plan.push([serverName, 'remove', '']);
    plan.push([serverName, 'unsupported', '']);
    continue;
  }
  const matchesDeclaration = isPresent && isDeepStrictEqual(currentServers[serverName], serverConfig);
  if (isPresent && !matchesDeclaration && !managedNameSet.has(serverName)) {
    plan.push([serverName, 'blocked', '']);
    continue;
  }
  const presentServerAction = matchesDeclaration ? 'keep' : 'replace';
  plan.push([serverName, isPresent ? presentServerAction : 'add', JSON.stringify(serverConfig)]);
}
process.stdout.write(plan.map(entry => entry.join('\t')).join('\n'));
