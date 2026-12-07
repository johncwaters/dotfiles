import fs from 'node:fs';
import path from 'node:path';
import net from 'node:net';
import crypto from 'node:crypto';
import { isDeepStrictEqual } from 'node:util';
import { fileURLToPath } from 'node:url';

export const syncedKeys = new Set([
  'autoRecoverSeconds', 'inputGraceSeconds', 'promptDetectionMs', 'notifyDebounceMs',
  'phoneEscalationMs', 'replayBufferKB', 'cursorBlink', 'debugMode', 'calmLayout',
  'detectBackgroundAgents', 'detectScheduledWakeups', 'recordSignals', 'antiSlopPrompt',
  'rtk', 'saneYolo', 'skipPermissionsByDefault', 'checkForUpdates', 'updateChannel',
  'autoResume', 'telegramNotifications', 'integrationBranch', 'worktreeRoot',
  'worktreeShare', 'worktreeAutoRebase', 'worktreeSyncOnStart', 'worktreeRerere',
  'repoRoots', 'changeMap', 'taskTitle', 'branchGc', 'postTurnChecks', 'visions',
  'coherence', 'benchmarks', 'posthog', 'usage', 'telegram', 'ingest',
  'agentApi', 'telemetry', 'workflows', 'trace', 'planReview', 'customAgents',
  'hooks', 'projects', 'millEnabled', 'scrollback', 'teams',
]);
const projectKeys = new Set(['id', 'name', 'customTitle', 'path', 'repos', 'agent', 'codexBypassHookTrust', 'dangerouslySkipPermissions']);
const secretName = /token|secret|apikey|api_key|password/i;
const runtimeName = /^(sessions?|sessionRecords|wasActive|resumeSessionId|pid|lastStartedAt|lastStoppedAt)$/i;
export const provisionerManagedProjectId = 'bcea0337-5a86-4f96-beb3-ea0ea1fcdcf7';
const isObject = value => value !== null && typeof value === 'object' && !Array.isArray(value);
const hasIds = value => Array.isArray(value) && value.every(entry => isObject(entry) && typeof entry.id === 'string');

function filterValue(value) {
  if (Array.isArray(value)) return value.map(filterValue);
  if (!isObject(value)) return value;
  return Object.fromEntries(Object.entries(value)
    .filter(([key]) => !secretName.test(key) && !runtimeName.test(key))
    .map(([key, entry]) => [key, filterValue(entry)]));
}

export function settingsFrom(config) {
  const settings = {};
  for (const [key, value] of Object.entries(config)) {
    if (!syncedKeys.has(key) || secretName.test(key)) continue;
    if (key === 'projects' && Array.isArray(value)) {
      settings[key] = value.map(project => filterValue(Object.fromEntries(Object.entries(project)
        .filter(([field]) => projectKeys.has(field)))));
      continue;
    }
    settings[key] = filterValue(value);
  }
  return settings;
}

export function translateHome(value, home, direction) {
  if (Array.isArray(value)) return value.map(entry => translateHome(entry, home, direction));
  if (isObject(value)) return Object.fromEntries(Object.entries(value).map(([key, entry]) => [key, translateHome(entry, home, direction)]));
  if (typeof value !== 'string') return value;
  if (direction === 'render') return value.replaceAll('{{HOME}}', home);
  const escapedHome = home.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return value.replace(new RegExp(`${escapedHome}(?=/|$|["'\\s])`, 'g'), '{{HOME}}');
}

function mergeValue(live, wanted, base, key, mode, warn, exists) {
  const isLiveProjectListAlreadySeeded = mode === 'apply' && key === 'projects' && Array.isArray(live) && live.length > 0;
  if (isLiveProjectListAlreadySeeded) return live;
  if ([live, wanted, base].every(value => value === undefined || hasIds(value)) && [live, wanted, base].some(Array.isArray)) {
    const liveById = new Map((live ?? []).map(entry => [entry.id, entry]));
    const wantedById = new Map((wanted ?? []).map(entry => [entry.id, entry]));
    const baseById = new Map((base ?? []).map(entry => [entry.id, entry]));
    const merged = [];
    for (const id of new Set([...liveById.keys(), ...wantedById.keys(), ...baseById.keys()])) {
      const entry = mergeValue(liveById.get(id), wantedById.get(id), baseById.get(id), `${key}.${id}`, mode, warn, exists);
      if (entry !== undefined) merged.push(entry);
    }
    return merged;
  }
  const hasUnavailableProject = mode === 'apply' && key.startsWith('projects.') && wanted?.path && !exists(wanted.path);
  if (mode === 'collect' && key.startsWith('projects.') && live === undefined && wanted?.path && !exists(wanted.path)) return wanted;
  if (base === undefined) {
    if (hasUnavailableProject) return live;
    if (mode === 'collect') return wanted ?? live;
    return live ?? wanted;
  }
  if (isDeepStrictEqual(live, wanted)) return live;
  const hasLiveChange = !isDeepStrictEqual(live, base);
  const hasFileChange = !isDeepStrictEqual(wanted, base);
  if (hasLiveChange && hasFileChange) warn(key);
  if (hasUnavailableProject) return live;
  if (hasLiveChange) return live;
  return wanted;
}

export function mergeSettings({ live, wanted, base, mode = 'apply', warn = key => console.log(`[warned] glimmervoid settings: conflict ${key}; keeping live`), exists = fs.existsSync }) {
  const merged = {};
  for (const key of new Set([...Object.keys(base), ...Object.keys(wanted), ...Object.keys(live)])) {
    const value = mergeValue(live[key], wanted[key], base[key], key, mode, warn, exists);
    if (value !== undefined) merged[key] = value;
  }
  return merged;
}

function preserveExcluded(live, synced, key = '') {
  if (hasIds(synced) && Array.isArray(live)) {
    return synced.map(entry => preserveExcluded(live.find(previous => previous?.id === entry.id), entry, key === 'projects' ? 'project' : key));
  }
  if (!isObject(live)) return synced;
  if (synced !== undefined && !isObject(synced)) {
    if (!isDeepStrictEqual(live, filterValue(live))) {
      console.log(`[warned] glimmervoid settings: ${key} contains excluded fields; keeping live`);
      return live;
    }
    return synced;
  }
  const restored = { ...synced };
  for (const [field, value] of Object.entries(live)) {
    if (secretName.test(field) || runtimeName.test(field) || (key === 'project' && !projectKeys.has(field))) {
      restored[field] = value;
      continue;
    }
    const protectedValue = preserveExcluded(value, synced?.[field], field);
    if (protectedValue !== undefined) restored[field] = protectedValue;
  }
  if (synced === undefined && Object.keys(restored).length === 0) return undefined;
  return restored;
}

export function readJson(filePath, fallback = {}) {
  let fileStatus;
  try {
    fileStatus = fs.lstatSync(filePath);
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
    return fallback;
  }
  if (!fileStatus.isFile()) throw new Error(`${filePath} must be a regular file`);
  const parsed = JSON.parse(fs.readFileSync(filePath, 'utf8'));
  if (!isObject(parsed)) throw new Error(`${filePath} must contain an object`);
  return parsed;
}

export function writeJson(filePath, value, originalBytes) {
  readJson(filePath);
  const serialized = `${JSON.stringify(value, null, 2)}\n`;
  if (fs.existsSync(filePath) && isDeepStrictEqual(readJson(filePath), value)) {
    fs.chmodSync(filePath, 0o600);
    return false;
  }
  const suffix = crypto.randomUUID();
  const stagedPath = path.join(path.dirname(filePath), `.settings-${suffix}`);
  fs.mkdirSync(path.dirname(filePath), { recursive: true, mode: 0o700 });
  try {
    fs.writeFileSync(stagedPath, serialized, { mode: 0o600, flag: 'wx' });
    if (originalBytes !== undefined) {
      if (fs.readFileSync(filePath, 'utf8') !== originalBytes) throw new Error('config changed during sync; rerun');
      fs.writeFileSync(`${filePath}.${suffix}.bak`, originalBytes, { mode: 0o600, flag: 'wx' });
    }
    fs.renameSync(stagedPath, filePath);
  } finally {
    fs.rmSync(stagedPath, { force: true });
  }
  return true;
}

export function planApply(config, wanted, base) {
  const live = settingsFrom(config);
  const merged = mergeSettings({ live, wanted: settingsFrom(wanted), base: settingsFrom(base) });
  const nextConfig = { ...config };
  for (const key of new Set([...Object.keys(live), ...Object.keys(merged)])) {
    if (!Object.hasOwn(merged, key)) {
      delete nextConfig[key];
      const protectedValue = preserveExcluded(config[key], undefined, key);
      if (protectedValue !== undefined) nextConfig[key] = protectedValue;
      continue;
    }
    nextConfig[key] = preserveExcluded(config[key], merged[key], key);
  }
  const nextBase = settingsFrom(base);
  for (const key of new Set([...Object.keys(wanted), ...Object.keys(base)])) {
    if (!syncedKeys.has(key)) continue;
    const advanced = advanceBase(merged[key], wanted[key], base[key]);
    delete nextBase[key];
    if (advanced !== undefined) nextBase[key] = advanced;
  }
  return { config: nextConfig, base: settingsFrom(nextBase) };
}

function advanceBase(merged, wanted, base) {
  if (hasIds(merged) && [wanted, base].every(value => value === undefined || hasIds(value))) {
    const mergedById = new Map(merged.map(entry => [entry.id, entry]));
    const wantedById = new Map((wanted ?? []).map(entry => [entry.id, entry]));
    const baseById = new Map((base ?? []).map(entry => [entry.id, entry]));
    return [...new Set([...wantedById.keys(), ...baseById.keys()])]
      .map(id => advanceBase(mergedById.get(id), wantedById.get(id), baseById.get(id)))
      .filter(entry => entry !== undefined);
  }
  if (merged === undefined && base === undefined) return undefined;
  if (isDeepStrictEqual(merged, wanted) || base === undefined) return wanted;
  return base;
}

export function portListens(port) {
  return new Promise(resolve => {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    const finish = isListening => { socket.destroy(); resolve(isListening); };
    socket.setTimeout(1000, () => finish(false));
    socket.once('connect', () => finish(true));
    socket.once('error', () => finish(false));
  });
}

async function runCommand() {
  const [command, configPath, settingsPath, basePath, home = process.env.HOME] = process.argv.slice(2);
  const original = fs.existsSync(configPath) ? fs.readFileSync(configPath, 'utf8') : undefined;
  const config = readJson(configPath);
  const wanted = translateHome(settingsFrom(readJson(settingsPath)), home, 'render');
  const base = settingsFrom(readJson(basePath));
  if (command === 'collect') {
    const merged = mergeSettings({ live: settingsFrom(config), wanted, base, mode: 'collect' });
    writeJson(settingsPath, translateHome(merged, home, 'tokenize'));
    writeJson(basePath, settingsFrom(config));
    return;
  }
  if (command !== 'apply') throw new Error('expected apply or collect');
  const planned = planApply(config, wanted, base);
  const serverKeepsOutsideWrites = process.env.GLIMMERVOID_SERVER_KEEPS_OUTSIDE_WRITES === '1';
  if (!isDeepStrictEqual(config, planned.config) && !serverKeepsOutsideWrites && await portListens(config.port ?? 3000)) {
    console.log('[warned] glimmervoid settings: changes pending; stop glimmervoid and rerun dot');
    return;
  }
  writeJson(configPath, planned.config, original);
  writeJson(basePath, planned.base);
}

if (process.argv[1] && fs.existsSync(process.argv[1]) && fileURLToPath(import.meta.url) === fs.realpathSync(process.argv[1])) await runCommand();
