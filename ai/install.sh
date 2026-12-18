#!/usr/bin/env bash
# Per-entry links preserve the runtime state beside them in ~/.claude (AGENTS.md).

if [[ -z "${dotfilesRepo:-}" ]]; then
  # shellcheck source=../script/lib/context.sh
  source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../script/lib" && pwd)/context.sh"
  requireAliasResolvesToRepo
fi

if [[ -n "${DOTFILES_UPGRADE:-}" ]]; then
  source "$dotfilesRepo/script/lib/packages.sh"
fi

claudeHome="$HOME/.claude"
codexHome="$HOME/.codex"
agyHome="$HOME/.gemini"
codexSkillsHome="$HOME/.agents"
agySkillsHome="$agyHome/config"
claudeSkillsDirectory="$claudeHome/skills"
repoSkillsDirectory="$dotfilesRepo/ai/skills"
profilePlanNames() {
  local action name
  while IFS=$'\t' read -r action name; do
    [[ "$action" == "$1" ]] || continue
    if [[ "$action" == source-* ]]; then
      printf '%s/%s\n' "$dotfilesRepo" "$name"
      continue
    fi
    printf '%s\n' "$name"
  done <<< "$profileConvergencePlan"
}

convergeAiProfileLink() {
  local label="$1" relativePath="$2" destination="$3"
  local sourcePath
  sourcePath="$(profilePlanNames "source-$relativePath")"
  convergeProfileLink "$label" "$relativePath" "$destination" "${sourcePath#"$dotfilesRepo/"}"
}

# A retired skill keeps its gitignored node_modules, so only SKILL.md marks it live.
entryIsLive() {
  local entryKind="$1" entryPath="$2"
  if [[ "$entryKind" == skills ]]; then
    [[ -f "$entryPath/SKILL.md" ]]
    return
  fi
  [[ -e "$entryPath" || -L "$entryPath" ]]
}

sharedEntryExists() {
  entryIsLive "$entryKind" "$repoEntriesDirectory/$1"
}

linkTargetsCurrentProfileEntry() {
  local entryName="$1" linkedEntryTarget="$2"
  local sourceProfile sourcePath
  for sourceProfile in "${aiProfileNames[@]}"; do
    sourcePath="profiles/$sourceProfile/$entryKind/$entryName"
    entryIsLive "$entryKind" "$dotfilesRepo/$sourcePath" || continue
    [[ "$linkedEntryTarget" == "$dotfilesAlias/$sourcePath" || "$linkedEntryTarget" == "$dotfilesRepo/$sourcePath" ]] && return 0
  done
  return 1
}

removeRetiredEntryLinks() {
  local retiredLinkScope="$1" entryKind="$2" entryLabel="$3" toolHome="${4:-$claudeHome}"
  local repoEntriesDirectory="$dotfilesRepo/ai/$entryKind"
  local installedEntriesDirectory="$toolHome/$entryKind"
  local installedEntryPath
  local entryName
  local linkedEntryTarget
  [[ -d "$installedEntriesDirectory" && ! -L "$installedEntriesDirectory" ]] || return 0
  shopt -s dotglob nullglob
  for installedEntryPath in "$installedEntriesDirectory"/*; do
    [[ -L "$installedEntryPath" ]] || continue
    entryName="${installedEntryPath##*/}"
    linkedEntryTarget="$(readlink -- "$installedEntryPath" 2>/dev/null || true)"
    case "$linkedEntryTarget" in
      "$dotfilesAlias/ai/$entryKind/"* | "$dotfilesRepo/ai/$entryKind/"*)
        [[ "$retiredLinkScope" == shared ]] || continue
        ! entryIsLive "$entryKind" "$repoEntriesDirectory/$entryName" || continue
        ;;
      "$dotfilesAlias/profiles/"*/$entryKind/* | "$dotfilesRepo/profiles/"*/$entryKind/*)
        [[ "$retiredLinkScope" == profile ]] || continue
        ! linkTargetsCurrentProfileEntry "$entryName" "$linkedEntryTarget" || continue
        ;;
      *) continue ;;
    esac
    rm -f -- "$installedEntryPath"
    noteApplied "$entryLabel $entryName" "retired link removed"
  done
  shopt -u dotglob nullglob
}

# Codex and agy load every SKILL.md under their skill homes, so a backup beside a foreign skill would still load.
isForeignEntryKept() {
  local installedEntryPath="$1" entryName="$2"
  [[ "$installedEntriesDirectory" != "$claudeHome/"* ]] || return 1
  [[ -e "$installedEntryPath" || -L "$installedEntryPath" ]] || return 1
  ! pathIsLinkIntoThisRepo "$installedEntryPath" || return 1
  noteWarned "$entryLabel $entryName" "a foreign entry holds this name, keeping it and skipping the repo $entryLabel"
}

linkSharedEntries() {
  local repoEntryPath
  local entryName
  shopt -s nullglob
  for repoEntryPath in "$repoEntriesDirectory"/*; do
    entryIsLive "$entryKind" "$repoEntryPath" || continue
    entryName="${repoEntryPath##*/}"
    ! isForeignEntryKept "$installedEntriesDirectory/$entryName" "$entryName" || continue
    linkEntry "$entryLabel $entryName" "${repoEntryPath#"$dotfilesRepo/"}" "$installedEntriesDirectory/$entryName"
  done
  shopt -u nullglob
}

linkProfileEntries() {
  local entryDirectory
  local repoEntryPath
  local entryName
  local sourceProfile
  local profileIndex
  declare -A linkedEntryNames=()
  shopt -s nullglob
  for ((profileIndex = ${#aiProfileNames[@]} - 1; profileIndex >= 0; profileIndex--)); do
    sourceProfile="${aiProfileNames[profileIndex]}"
    entryDirectory="$dotfilesRepo/profiles/$sourceProfile/$entryKind"
    for repoEntryPath in "$entryDirectory"/*; do
      entryIsLive "$entryKind" "$repoEntryPath" || continue
      entryName="${repoEntryPath##*/}"
      [[ -z "${linkedEntryNames[$entryName]:-}" ]] || continue
      linkedEntryNames["$entryName"]=1
      if sharedEntryExists "$entryName"; then
        noteWarned "$entryLabel $entryName" "profile $entryLabel conflicts with shared $entryLabel, keeping shared $entryLabel"
        continue
      fi
      ! isForeignEntryKept "$installedEntriesDirectory/$entryName" "$entryName" || continue
      linkEntry "$entryLabel $entryName" "${repoEntryPath#"$dotfilesRepo/"}" "$installedEntriesDirectory/$entryName"
    done
  done
  shopt -u nullglob
}

moveEntryDirectoryAsideUnlessPlain() {
  if [[ ! -L "$installedEntriesDirectory" ]] && [[ ! -e "$installedEntriesDirectory" || -d "$installedEntriesDirectory" ]]; then
    return 0
  fi
  moveExistingAside "$entryKind directory" "$installedEntriesDirectory"
}

convergeSharedEntryDirectory() {
  local entryKind="$1"
  local entryLabel="$2"
  local toolHome="${3:-$claudeHome}"
  local repoEntriesDirectory="$dotfilesRepo/ai/$entryKind"
  local installedEntriesDirectory="$toolHome/$entryKind"
  moveEntryDirectoryAsideUnlessPlain
  mkdir -p -- "$installedEntriesDirectory"
  removeRetiredEntryLinks shared "$entryKind" "$entryLabel" "$toolHome"
  linkSharedEntries
}

convergeProfileEntryDirectory() {
  local entryKind="$1"
  local entryLabel="$2"
  local toolHome="${3:-$claudeHome}"
  local repoEntriesDirectory="$dotfilesRepo/ai/$entryKind"
  local installedEntriesDirectory="$toolHome/$entryKind"
  [[ -d "$installedEntriesDirectory" && ! -L "$installedEntriesDirectory" ]] || return 0
  removeRetiredEntryLinks profile "$entryKind" "$entryLabel" "$toolHome"
  linkProfileEntries
}

skillDependenciesAreStale() {
  local installedLockPath="$1/node_modules/.package-lock.json"
  [[ ! -f "$installedLockPath" || "$1/package-lock.json" -nt "$installedLockPath" ]]
}

installSkillBrowser() {
  local skillDirectory="$1"
  local skillName="$2"
  local playwrightCliPath="$skillDirectory/node_modules/.bin/playwright-core"
  [[ -x "$playwrightCliPath" ]] || return 0
  if ! "$playwrightCliPath" install --only-shell chromium; then
    noteWarned "skill $skillName browser" "Chromium headless shell install failed"
    return 0
  fi
  installHeadlessShellLibraries "$playwrightCliPath" "$skillName"
}

headlessShellLacksLibraries() {
  local headlessShellPath
  for headlessShellPath in "$HOME"/.cache/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell; do
    [[ -x "$headlessShellPath" ]] || continue
    env -u LD_LIBRARY_PATH ldd "$headlessShellPath" 2>/dev/null | grep -q 'not found' && return 0
  done
  return 1
}

installHeadlessShellLibraries() {
  local playwrightCliPath="$1"
  local skillName="$2"
  isDarwin && return 0
  headlessShellLacksLibraries || return 0
  local manualInstallHint="missing; run: $playwrightCliPath install-deps chromium --dry-run, then sudo /usr/bin/apt-get install the listed packages"
  local dependencyReport
  local missingPackages=()
  dependencyReport="$("$playwrightCliPath" install-deps chromium --dry-run 2>&1 || true)"
  mapfile -t missingPackages < <(sed -nE 's/^  ([^[:space:]]+)$/\1/p' <<< "$dependencyReport")
  if (( ${#missingPackages[@]} == 0 )); then
    noteWarned "skill $skillName browser libraries" "$manualInstallHint"
    return 0
  fi
  if sudo -n /usr/bin/apt-get install -y --no-install-recommends "${missingPackages[@]}"; then
    noteApplied "skill $skillName browser libraries" "installed through apt-get from playwright-core install-deps --dry-run"
    return 0
  fi
  noteWarned "skill $skillName browser libraries" "$manualInstallHint"
}

installLockedSkillDependencies() {
  local skillLockPath
  local skillDirectory
  local skillName
  command -v node > /dev/null 2>&1 || return 0
  command -v npm > /dev/null 2>&1 || return 0
  for skillLockPath in "$@"; do
    skillDirectory="$(dirname -- "$skillLockPath")"
    skillName="$(basename -- "$skillDirectory")"
    if skillDependenciesAreStale "$skillDirectory" && ! (cd -- "$skillDirectory" && npm ci --omit=dev); then
      noteWarned "skill $skillName dependencies" "npm ci failed"
      continue
    fi
    installSkillBrowser "$skillDirectory" "$skillName"
  done
}

installSharedSkillDependencies() {
  local skillLockPaths=()
  shopt -s nullglob
  skillLockPaths=("$repoSkillsDirectory"/*/package-lock.json)
  shopt -u nullglob
  installLockedSkillDependencies "${skillLockPaths[@]}"
}

installProfileSkillDependencies() {
  local skillLockPaths=()
  local skillDirectory
  local skillName
  local profileIndex
  declare -A seenSkillNames=()
  shopt -s nullglob
  for ((profileIndex = ${#aiProfileNames[@]} - 1; profileIndex >= 0; profileIndex--)); do
    for skillDirectory in "$dotfilesRepo/profiles/${aiProfileNames[profileIndex]}/skills"/*/; do
      skillDirectory="${skillDirectory%/}"
      skillName="$(basename -- "$skillDirectory")"
      [[ -z "${seenSkillNames[$skillName]:-}" ]] || continue
      seenSkillNames["$skillName"]=1
      ! entryIsLive skills "$repoSkillsDirectory/$skillName" || continue
      [[ -f "$skillDirectory/package-lock.json" ]] || continue
      skillLockPaths+=("$skillDirectory/package-lock.json")
    done
  done
  shopt -u nullglob
  installLockedSkillDependencies "${skillLockPaths[@]}"
}

convergeSharedEntryDirectory skills skill
convergeSharedEntryDirectory skills "Codex skill" "$codexSkillsHome"
convergeSharedEntryDirectory skills "agy skill" "$agySkillsHome"
convergeSharedEntryDirectory agents agent
convergeSharedEntryDirectory workflows workflow
installSharedSkillDependencies

renderAgyLaneAgents() {
  local agyAgentsDirectory="$agySkillsHome/agents"
  local claudeAgentPath agentName stagedPath previousNames retiredName
  local renderedNames=""
  local renderArguments=()
  local argumentIndex
  if ! command -v node > /dev/null 2>&1; then
    noteWarned "agy lane agents" "node not found, convergence skipped"
    return 0
  fi
  mkdir -p -- "$agyAgentsDirectory"
  for claudeAgentPath in "$dotfilesRepo/ai/agents"/*.md; do
    agentName="${claudeAgentPath##*/}"
    agentName="${agentName%.md}"
    renderedNames+="${renderedNames:+$'\n'}$agentName"
    clearDestinationIfNotPlainFile "agy agent $agentName" "$agyAgentsDirectory/$agentName.md" || continue
    stagedPath="$(mktemp "$agyAgentsDirectory/.dotfiles-render.XXXXXX")"
    renderArguments+=("$claudeAgentPath" "$stagedPath")
  done
  node "$dotfilesRepo/ai/render-agy-agent.mjs" "${renderArguments[@]}" || true
  for ((argumentIndex = 0; argumentIndex < ${#renderArguments[@]}; argumentIndex += 2)); do
    agentName="${renderArguments[argumentIndex]##*/}"
    agentName="${agentName%.md}"
    stagedPath="${renderArguments[argumentIndex + 1]}"
    if [[ ! -s "$stagedPath" ]]; then
      rm -f -- "$stagedPath"
      noteWarned "agy agent $agentName" "render failed"
      continue
    fi
    commitStagedFile "agy agent $agentName" "$stagedPath" "$agyAgentsDirectory/$agentName.md" "rendered"
  done
  previousNames="$(readDotfilesState ai-managed-agy-agents || true)"
  while IFS= read -r retiredName; do
    [[ -n "$retiredName" && ! -f "$dotfilesRepo/ai/agents/$retiredName.md" ]] || continue
    rm -f -- "$agyAgentsDirectory/$retiredName.md" "$(renderedCopyPath "$agyAgentsDirectory/$retiredName.md")"
    noteApplied "agy agent $retiredName" "retired render removed"
  done <<< "$previousNames"
  writeDotfilesState ai-managed-agy-agents "$renderedNames"
}

renderAgyLaneAgents

linkEntry "AGENTS.md" "ai/AGENTS.md" "$claudeHome/AGENTS.md"
linkEntry "MODELS.md" "ai/MODELS.md" "$claudeHome/MODELS.md"
linkEntry "tsconfig.json" "ai/tsconfig.json" "$claudeHome/tsconfig.json"
linkEntry "types" "ai/types" "$claudeHome/types"
linkEntry "hooks" "ai/hooks" "$claudeHome/hooks"
linkEntry "hud" "ai/hud" "$claudeHome/hud"

if [[ -z "${profileName:-}" ]]; then
  noteWarned "profile files" "no profile resolved, profile-dependent convergence skipped"
  finishTopic
fi

if ! profileConvergencePlan="$(node "$dotfilesRepo/ai/profile-config.mjs" "$profileName")"; then
  noteWarned "profile files" "could not read profile policy, profile-dependent convergence skipped"
  finishTopic
fi
mapfile -t aiProfileNames < <(profilePlanNames include-profile)
profileHooksSource="$(profilePlanNames source-hooks)"
profileCodexHooksSource="$(profilePlanNames source-codex-hooks.json)"
profileAgyHooksSource="$(profilePlanNames source-agy-hooks.json)"
profileMcpServersSource="$(profilePlanNames source-mcp-servers.json)"

convergeProfileEntryDirectory skills skill
convergeProfileEntryDirectory skills "Codex skill" "$codexSkillsHome"
convergeProfileEntryDirectory skills "agy skill" "$agySkillsHome"
installProfileSkillDependencies

# Codex and agy read one global AGENTS.md with no imports, so the profile rules are rendered into it.
renderProfileAgents() {
  local label="$1"
  local toolHome="$2"
  local agentOnlyRulesPath="${3:-}"
  local agentsPath="$toolHome/AGENTS.md"
  local profileAgentsPath="$(profilePlanNames source-AGENTS.md)"
  mkdir -p -- "$toolHome"
  if pathIsLinkIntoThisRepo "$agentsPath"; then
    rm -f -- "$agentsPath"
  fi
  clearDestinationIfNotPlainFile "$label" "$agentsPath" || return 0
  local stagedPath
  stagedPath="$(mktemp "$toolHome/.dotfiles-render.XXXXXX")"
  cat -- "$dotfilesRepo/ai/AGENTS.md" > "$stagedPath"
  if [[ -n "${profileName:-}" && -f "$profileAgentsPath" ]]; then
    printf '\n' >> "$stagedPath"
    cat -- "$profileAgentsPath" >> "$stagedPath"
  fi
  if [[ -n "$agentOnlyRulesPath" ]]; then
    printf '\n' >> "$stagedPath"
    cat -- "$agentOnlyRulesPath" >> "$stagedPath"
  fi
  commitStagedFile "$label" "$stagedPath" "$agentsPath" "rendered"
}

renderProfileAgents "Codex AGENTS.md" "$codexHome" "$dotfilesRepo/ai/codex-tools.md"
renderProfileAgents "agy AGENTS.md" "$agyHome" "$dotfilesRepo/ai/agy-tools.md"

retireKimi() {
  local kimiAgentsPath="$HOME/.kimi-code/AGENTS.md"
  clearDotfilesState ai-managed-kimi-mcp-servers
  [[ -f "$kimiAgentsPath" ]] || return 0
  if destinationHoldsHandEdits "$kimiAgentsPath"; then
    noteWarned "Kimi AGENTS.md" "hand edits kept at $kimiAgentsPath; remove it once they are saved elsewhere"
    return 0
  fi
  rm -f -- "$kimiAgentsPath" "$(renderedCopyPath "$kimiAgentsPath")"
  noteApplied "Kimi AGENTS.md" "retired render removed"
}

retireKimi

mcpPlanNeedsClaude() {
  local serverAction
  while IFS=$'\t' read -r _ serverAction _; do
    case "$serverAction" in
      add | replace | remove) return 0 ;;
    esac
  done <<< "$1"
  return 1
}

planMcpConvergence() {
  node - "$profileMcpServersSource" "$@" 2>/dev/null <<'NODE'
const fs = require('node:fs');
const { isDeepStrictEqual } = require('node:util');
const [declarationPath, runtimePath, managedNames, runtimeShape] = process.argv.slice(2);
const declaredServers = fs.existsSync(declarationPath)
  ? JSON.parse(fs.readFileSync(declarationPath, 'utf8')) : {};
if (!declaredServers || typeof declaredServers !== 'object' || Array.isArray(declaredServers)) process.exit(1);
let currentServers = {};
try {
  currentServers = JSON.parse(fs.readFileSync(runtimePath, 'utf8'))?.mcpServers ?? {};
} catch {}
if (!currentServers || typeof currentServers !== 'object' || Array.isArray(currentServers)) currentServers = {};
const managedNameSet = new Set(managedNames.split('\n').filter(Boolean));
const serverNames = new Set([...managedNameSet, ...Object.keys(declaredServers)]);
// Shape `agy mcp add` writes; agy speaks only stdio and http, and owns `disabled` through `agy mcp enable|disable`.
function agyServerConfig({ type, url, ...serverConfig }, currentConfig) {
  if (type === 'sse') return undefined;
  const transportConfig = url === undefined ? serverConfig : { serverUrl: url, ...serverConfig };
  if (currentConfig === undefined) return { ...transportConfig, disabled: false };
  const hasDisabledToggle = Boolean(currentConfig) && typeof currentConfig === 'object' && Object.hasOwn(currentConfig, 'disabled');
  return hasDisabledToggle ? { ...transportConfig, disabled: currentConfig.disabled } : transportConfig;
}
const CODEX_TRANSPORT_KEYS = new Set(['url', 'http_headers', 'env_http_headers', 'bearer_token_env_var', 'command', 'args', 'env', 'cwd']);
function codexServerConfig({ type, headers, ...serverConfig }, currentConfig) {
  if (type === 'sse') return undefined;
  if (Object.values(headers ?? {}).some(headerValue => String(headerValue).includes('${'))) return undefined;
  const transportConfig = headers === undefined ? serverConfig : { ...serverConfig, http_headers: headers };
  const isCurrentConfigObject = Boolean(currentConfig) && typeof currentConfig === 'object' && !Array.isArray(currentConfig);
  const carbonUnitSettings = isCurrentConfigObject
    ? Object.fromEntries(Object.entries(currentConfig).filter(([key]) => !CODEX_TRANSPORT_KEYS.has(key))) : {};
  return { ...transportConfig, ...carbonUnitSettings };
}
const runtimeServerConfigByShape = { agy: agyServerConfig, codex: codexServerConfig };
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
  const serverAction = isPresent ? (matchesDeclaration ? 'keep' : 'replace') : 'add';
  plan.push([serverName, serverAction, JSON.stringify(serverConfig)]);
}
process.stdout.write(plan.map(entry => entry.join('\t')).join('\n'));
NODE
}

addRuntimeMcpServer() {
  local runtime="$1" serverName="$2" serverConfig="$3"
  if [[ "$runtime" == codex ]]; then
    node "$dotfilesRepo/ai/codex-mcp-servers.mjs" write "$codexHome" "$serverName" "$serverConfig" > /dev/null 2>&1
    return
  fi
  claude mcp add-json --scope user "$serverName" "$serverConfig" > /dev/null 2>&1
}

removeRuntimeMcpServer() {
  local runtime="$1" serverName="$2"
  if [[ "$runtime" == codex ]]; then
    node "$dotfilesRepo/ai/codex-mcp-servers.mjs" write "$codexHome" "$serverName" "" > /dev/null 2>&1
    return
  fi
  claude mcp remove --scope user "$serverName" > /dev/null 2>&1
}

convergeMcpServers() {
  local runtime="$1" label="$2" stateName="$3"
  local convergencePlan
  local codexServers
  local managedNames
  local recordedNames=""
  local remainingNames=""
  local serverName
  local serverAction
  local serverConfig
  if ! command -v node > /dev/null 2>&1; then
    noteWarned "$label" "node not found, convergence skipped"
    return 0
  fi
  managedNames="$(readDotfilesState "$stateName" || true)"
  if [[ "$runtime" == codex ]] && ! codexServers="$(node "$dotfilesRepo/ai/codex-mcp-servers.mjs" read "$codexHome" 2> /dev/null)"; then
    noteWarned "$label" "could not read the Codex config, convergence skipped"
    return 0
  fi
  if [[ "$runtime" == codex ]] && ! convergencePlan="$(planMcpConvergence <(printf '%s' "$codexServers") "$managedNames" codex)"; then
    noteWarned "$label" "could not read profile declarations, convergence skipped"
    return 0
  fi
  if [[ "$runtime" == claude ]] && ! convergencePlan="$(planMcpConvergence "$HOME/.claude.json" "$managedNames" claude)"; then
    noteWarned "$label" "could not read profile declarations, convergence skipped"
    return 0
  fi
  if ! command -v "$runtime" > /dev/null 2>&1; then
    mcpPlanNeedsClaude "$convergencePlan" || return 0
    noteWarned "$label" "$runtime not found, convergence skipped"
    return 0
  fi
  while IFS=$'\t' read -r serverName serverAction serverConfig; do
    [[ -n "$serverName" ]] || continue
    [[ "$serverAction" != blocked && "$serverAction" != unsupported ]] || continue
    recordedNames+="${recordedNames:+$'\n'}$serverName"
  done <<< "$convergencePlan"
  writeDotfilesState "$stateName" "$recordedNames"
  if [[ "$(readDotfilesState "$stateName" || true)" != "$recordedNames" ]]; then
    noteWarned "$label" "could not record managed names, convergence skipped"
    return 0
  fi
  while IFS=$'\t' read -r serverName serverAction serverConfig; do
    [[ -n "$serverName" ]] || continue
    [[ "$serverAction" != forget ]] || continue
    if [[ "$serverAction" == blocked ]]; then
      noteWarned "${label% servers} $serverName" "an unmanaged server with this name blocks convergence"
      continue
    fi
    if [[ "$serverAction" == unsupported ]]; then
      noteWarned "${label% servers} $serverName" "its declared transport is not supported here, convergence skipped"
      continue
    fi
    if [[ "$serverAction" == remove || "$serverAction" == replace ]]; then
      if ! removeRuntimeMcpServer "$runtime" "$serverName"; then
        noteWarned "${label% servers} $serverName" "remove failed"
        remainingNames+="${remainingNames:+$'\n'}$serverName"
        continue
      fi
      noteApplied "${label% servers} $serverName" "removed"
      [[ "$serverAction" != remove ]] || continue
    fi
    remainingNames+="${remainingNames:+$'\n'}$serverName"
    [[ "$serverAction" != keep ]] || continue
    if addRuntimeMcpServer "$runtime" "$serverName" "$serverConfig"; then
      noteApplied "${label% servers} $serverName" "added"
      continue
    fi
    noteWarned "${label% servers} $serverName" "add failed"
  done <<< "$convergencePlan"
  writeDotfilesState "$stateName" "$remainingNames"
}

convergeFileMcpServers() {
  local label="$1" mcpConfigPath="$2" stateName="$3" runtimeShape="$4"
  local configDirectory configFileName
  configDirectory="$(dirname -- "$mcpConfigPath")"
  configFileName="$(basename -- "$mcpConfigPath")"
  local convergencePlan
  local managedNames
  local recordedNames=""
  local remainingNames=""
  local serverName
  local serverAction
  local serverConfig
  if ! command -v node > /dev/null 2>&1; then
    noteWarned "$label" "node not found, convergence skipped"
    return 0
  fi
  if ! pathIsPlainFileOrAbsent "$mcpConfigPath"; then
    noteWarned "$label" "$configFileName is not a plain file, convergence skipped"
    return 0
  fi
  # The planner reads an unparseable file as empty and would claim hand-added names before the write fails.
  if [[ -f "$mcpConfigPath" ]] && ! node -e '
const isPlainObject = value => Boolean(value) && typeof value === "object" && !Array.isArray(value);
const mcpConfigText = require("node:fs").readFileSync(process.argv[1], "utf8");
const mcpConfig = mcpConfigText.trim() ? JSON.parse(mcpConfigText) : {};
process.exit(isPlainObject(mcpConfig) && (mcpConfig.mcpServers === undefined || isPlainObject(mcpConfig.mcpServers)) ? 0 : 1)' "$mcpConfigPath" 2>/dev/null; then
    noteWarned "$label" "could not read $configFileName, convergence skipped"
    return 0
  fi
  managedNames="$(readDotfilesState "$stateName" || true)"
  if ! convergencePlan="$(planMcpConvergence "$mcpConfigPath" "$managedNames" "$runtimeShape")"; then
    noteWarned "$label" "could not read profile declarations, convergence skipped"
    return 0
  fi
  while IFS=$'\t' read -r serverName serverAction serverConfig; do
    [[ -n "$serverName" ]] || continue
    if [[ "$serverAction" == blocked ]]; then
      noteWarned "${label% servers} $serverName" "an unmanaged server with this name blocks convergence"
      continue
    fi
    if [[ "$serverAction" == unsupported ]]; then
      noteWarned "${label% servers} $serverName" "its declared transport is not supported here, convergence skipped"
      continue
    fi
    recordedNames+="${recordedNames:+$'\n'}$serverName"
    case "$serverAction" in
      keep | add | replace) remainingNames+="${remainingNames:+$'\n'}$serverName" ;;
    esac
  done <<< "$convergencePlan"
  writeDotfilesState "$stateName" "$recordedNames"
  if [[ "$(readDotfilesState "$stateName" || true)" != "$recordedNames" ]]; then
    noteWarned "$label" "could not record managed names, convergence skipped"
    return 0
  fi
  mkdir -p -- "$configDirectory"
  local stagedPath
  stagedPath="$(mktemp "$configDirectory/.dotfiles-mcp.XXXXXX")"
  if ! node - "$mcpConfigPath" "$stagedPath" "$convergencePlan" 2>/dev/null <<'NODE'
const fs = require('node:fs');
const [mcpConfigPath, stagedPath, convergencePlan] = process.argv.slice(2);
const mcpConfigText = fs.existsSync(mcpConfigPath) ? fs.readFileSync(mcpConfigPath, 'utf8') : '';
const mcpConfig = mcpConfigText.trim() ? JSON.parse(mcpConfigText) : {};
if (!mcpConfig || typeof mcpConfig !== 'object' || Array.isArray(mcpConfig)) process.exit(1);
mcpConfig.mcpServers ??= {};
for (const planLine of convergencePlan.split('\n').filter(Boolean)) {
  const [serverName, serverAction, serverConfig] = planLine.split('\t');
  if (serverAction === 'remove') delete mcpConfig.mcpServers[serverName];
  if (serverAction === 'add' || serverAction === 'replace') mcpConfig.mcpServers[serverName] = JSON.parse(serverConfig);
}
fs.writeFileSync(stagedPath, `${JSON.stringify(mcpConfig, null, 2)}\n`);
NODE
  then
    rm -f -- "$stagedPath"
    noteWarned "$label" "could not read $configFileName, convergence skipped"
    return 0
  fi
  chmod 600 "$stagedPath"
  if [[ ! -f "$mcpConfigPath" && -z "$remainingNames" ]] || filesAreIdentical "$stagedPath" "$mcpConfigPath"; then
    rm -f -- "$stagedPath"
    writeDotfilesState "$stateName" "$remainingNames"
    return 0
  fi
  mv -f -- "$stagedPath" "$mcpConfigPath"
  writeDotfilesState "$stateName" "$remainingNames"
  noteApplied "$label" "converged"
}

renderAgentHooks() {
  local label="$1" basePath="$2" declarationPath="$3" hooksPath="$4" stateName="$5" groupName="${6:-}"
  local stagedPath
  if ! command -v node > /dev/null 2>&1; then
    noteWarned "$label" "node not on PATH"
    return 0
  fi
  dotfilesStatePath "$stateName" || return 0
  mkdir -p -- "$(dirname -- "$hooksPath")"
  stagedPath="$(mktemp "$(dirname -- "$hooksPath")/.dotfiles-hooks.XXXXXX")"
  if ! node "$dotfilesRepo/ai/render-hooks.mjs" "$basePath" "$declarationPath" "$hooksPath" "$stagedPath" "$dotfilesStatePathValue" $groupName; then
    rm -f -- "$stagedPath"
    noteWarned "$label" "could not render hooks, convergence skipped"
    return 0
  fi
  if ! clearDestinationIfNotPlainFile "$label" "$hooksPath"; then
    rm -f -- "$stagedPath"
    return 0
  fi
  commitStagedFile "$label" "$stagedPath" "$hooksPath" "rendered"
}

renderCodexHooks() {
  local basePath="$dotfilesRepo/ai/codex-hooks.base.json"
  local declarationPath="$basePath"
  if [[ -f "$profileCodexHooksSource" ]]; then
    declarationPath="$profileCodexHooksSource"
  fi
  renderAgentHooks "Codex hooks" "$basePath" "$declarationPath" "$codexHome/hooks.json" ai-codex-owned-hook-commands
  clearDotfilesState ai-codex-hook-trust-epoch
  clearDotfilesState ai-codex-hook-trust-baseline
  trustRenderedCodexHooks
}

trustRenderedCodexHooks() {
  local trustedCount
  command -v codex > /dev/null 2>&1 || return 0
  [[ -f "$codexHome/hooks.json" ]] || return 0
  dotfilesStatePath ai-codex-owned-hook-commands || return 0
  [[ -f "$dotfilesStatePathValue" ]] || return 0
  if ! trustedCount="$(node "$dotfilesRepo/ai/trust-codex-hooks.mjs" "$codexHome/hooks.json" "$dotfilesStatePathValue")"; then
    noteWarned "Codex hook trust" "could not trust the rendered hooks; review them with /hooks in the Codex TUI"
    return 0
  fi
  [[ "$trustedCount" == 0 ]] || noteApplied "Codex hook trust" "trusted $trustedCount rendered hooks"
}

renderAgyHooks() {
  local basePath="$dotfilesRepo/ai/agy-hooks.base.json"
  local declarationPath="$basePath"
  if [[ -f "$profileAgyHooksSource" ]]; then
    declarationPath="$profileAgyHooksSource"
  fi
  renderAgentHooks "agy hooks" "$basePath" "$declarationPath" "$agyHome/config/hooks.json" ai-agy-owned-hook-commands dotfiles
}

renderAgySettings() {
  local label="agy settings.json"
  local agySettingsPath="$agyHome/antigravity-cli/settings.json"
  local basePath="$dotfilesRepo/ai/agy-settings.base.json"
  local stagedPath
  if ! command -v node > /dev/null 2>&1; then
    noteWarned "$label" "node not on PATH"
    return 0
  fi
  dotfilesStatePath ai-agy-owned-deny-rules || return 0
  mkdir -p -- "$(dirname -- "$agySettingsPath")"
  if ! clearDestinationIfNotPlainFile "$label" "$agySettingsPath"; then
    return 0
  fi
  stagedPath="$(mktemp "$(dirname -- "$agySettingsPath")/.dotfiles-agy-settings.XXXXXX")"
  if ! node - "$basePath" "$agySettingsPath" "$stagedPath" "$dotfilesStatePathValue" 2>/dev/null <<'NODE'
const fs = require('node:fs');
const [basePath, runtimePath, stagedPath, statePath] = process.argv.slice(2);
const base = JSON.parse(fs.readFileSync(basePath, 'utf8'));
const declaredDeny = Array.isArray(base?.permissions?.deny) ? base.permissions.deny : [];
const runtimeText = fs.existsSync(runtimePath) ? fs.readFileSync(runtimePath, 'utf8') : '';
const runtime = runtimeText.trim() ? JSON.parse(runtimeText) : {};
if (!runtime || typeof runtime !== 'object' || Array.isArray(runtime)) process.exit(1);
let ownedRules = new Set();
if (fs.existsSync(statePath)) {
  if (!fs.lstatSync(statePath).isFile()) process.exit(1);
  ownedRules = new Set(JSON.parse(fs.readFileSync(statePath, 'utf8')));
}
const permissions = runtime.permissions && typeof runtime.permissions === 'object' && !Array.isArray(runtime.permissions)
  ? { ...runtime.permissions } : {};
const existingDeny = Array.isArray(permissions.deny) ? permissions.deny : [];
const preservedDeny = existingDeny.filter((rule) => !ownedRules.has(rule) && !declaredDeny.includes(rule));
permissions.deny = [...declaredDeny, ...preservedDeny];
const merged = { ...runtime, permissions };
const stagedStatePath = `${statePath}.${process.pid}`;
fs.writeFileSync(stagedStatePath, `${JSON.stringify(declaredDeny)}\n`, { mode: 0o600 });
fs.renameSync(stagedStatePath, statePath);
fs.writeFileSync(stagedPath, `${JSON.stringify(merged, null, 2)}\n`, { mode: 0o600 });
NODE
  then
    rm -f -- "$stagedPath"
    noteWarned "$label" "could not converge agy settings, skipped"
    return 0
  fi
  commitStagedFile "$label" "$stagedPath" "$agySettingsPath" "rendered"
}

bubblewrapCanCreateUserNamespace() {
  /usr/bin/bwrap --ro-bind / / true > /dev/null 2>&1
}

apparmorDeniesBubblewrapUserNamespace() {
  local bubblewrapOutput
  bubblewrapOutput="$(/usr/bin/bwrap --ro-bind / / true 2>&1)" && return 1
  [[ "$bubblewrapOutput" == *'setting up uid map: Permission denied'* ]]
}

kernelRestrictsUnprivilegedUserNamespaces() {
  [[ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2> /dev/null)" == 1 ]]
}

runningInTestSandbox() {
  sandboxMarkerIsThisAccountsOwn && ! homeIsTheAccountsOwnHome
}

convergeBubblewrapUserNamespaces() {
  local label="bwrap AppArmor profile"
  local profilePath=/etc/apparmor.d/bwrap
  local stagedPath
  local writeStatus=0
  isDarwin && return 0
  runningInTestSandbox && return 0
  [[ -x /usr/bin/bwrap ]] || return 0
  kernelRestrictsUnprivilegedUserNamespaces || return 0
  apparmorDeniesBubblewrapUserNamespace || return 0
  declare -F runPackageManagerCommand > /dev/null || source "$dotfilesRepo/script/lib/packages.sh"
  declare -F installRootFileIfChanged > /dev/null || source "$dotfilesRepo/script/lib/apt.sh"
  stagedPath="$(mktemp "${TMPDIR:-/tmp}/dotfiles-apparmor.XXXXXX")"
  cp -- "$dotfilesRepo/ai/apparmor/bwrap" "$stagedPath"
  installRootFileIfChanged "$label" "$stagedPath" "$profilePath" || writeStatus=$?
  ((writeStatus != 1)) || return 0
  if ! runPackageManagerCommand apparmor_parser -r "$profilePath" > /dev/null 2>&1; then
    noteWarned "$label" "apparmor_parser -r $profilePath failed"
    return 0
  fi
  if ! bubblewrapCanCreateUserNamespace; then
    noteWarned "$label" "loaded, but bwrap still cannot create a user namespace"
    return 0
  fi
  noteApplied "$label" "loaded; bwrap may create user namespaces"
}

syntaxEngineProbeStatus() {
  local probeStatus=0
  node "$dotfilesRepo/ai/hooks/validate-file.mjs" --probe-engine > /dev/null 2>&1 || probeStatus=$?
  printf '%s\n' "$probeStatus"
}

repairSyntaxEngine() {
  [[ "$(syntaxEngineProbeStatus)" == 1 ]] || return 0
  declare -F installGlobalNpmPackage > /dev/null || source "$dotfilesRepo/script/lib/packages.sh"
  local packageSource
  packageSource="$(listGlobalNpmPackages | awk -F '\t' '$1 == "@biomejs/biome" { print $1 ($2 == "" ? "" : "@" $2) }')" || true
  if [[ -z "$packageSource" ]]; then
    noteWarned "syntax engine" "biome cannot start and npm does not list it; the format guard checks JSON only"
    return 0
  fi
  noteStarting "syntax engine" "cannot start; npm install -g $packageSource"
  installGlobalNpmPackage "$packageSource" > /dev/null 2>&1 || true
  if [[ "$(syntaxEngineProbeStatus)" == 0 ]]; then
    noteInstalled "syntax engine" "reinstalled $packageSource"
    return 0
  fi
  noteWarned "syntax engine" "biome cannot start; the format guard checks JSON only"
}

# CLAUDE.md must be a plain file for Claude Code to follow its imports (AGENTS.md).
claudeImports=("@AGENTS.md")
if [[ -n "$(profilePlanNames source-AGENTS.md)" ]]; then
  claudeImports+=("@AGENTS.profile.md")
fi
writePlainFile "CLAUDE.md" "$claudeHome/CLAUDE.md" rendered printf '%s\n' "${claudeImports[@]}"

convergeAiProfileLink "AGENTS.profile.md" "AGENTS.md" "$claudeHome/AGENTS.profile.md"
convergeAiProfileLink "review-checklist.md" "review-checklist.md" "$claudeHome/review-checklist.md"
convergeAiProfileLink "owned-repos.txt" "owned-repos.txt" "$claudeHome/owned-repos.txt"

convergeAiProfileLink "profile hooks" "hooks" "$claudeHome/profile-hooks"
profileSettingsOverlayPath="$(profilePlanNames source-settings.overlay.json)"
if [[ ! -f "$profileSettingsOverlayPath" ]]; then
  profileSettingsOverlayPath=""
fi
renderJsonTemplate "settings.json" \
  "$dotfilesRepo/ai/render-settings.mjs" \
  "$dotfilesRepo/ai/settings.base.json" \
  "$profileSettingsOverlayPath" \
  "$claudeHome/settings.json"
renderCodexHooks
renderAgyHooks
renderAgySettings
convergeBubblewrapUserNamespaces
repairSyntaxEngine
convergeMcpServers claude "MCP servers" ai-managed-mcp-servers
if command -v codex > /dev/null 2>&1; then
  convergeMcpServers codex "Codex MCP servers" ai-managed-codex-mcp-servers
fi
convergeFileMcpServers "agy MCP servers" "$agySkillsHome/mcp_config.json" ai-managed-agy-mcp-servers agy

upgradeEnabledClaudePlugins() {
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  command -v claude >/dev/null 2>&1 || return 0
  local enabledPlugins
  local pluginId
  local marketplaceName
  local pluginListing
  local parsedPlugins
  local installedVersion
  local availableVersion
  declare -A enabledPluginIds=()
  declare -A refreshedMarketplaces=()
  declare -A failedMarketplaces=()
  if ! enabledPlugins="$(node -e '
    const settings = JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8"));
    for (const [pluginId, isEnabled] of Object.entries(settings.enabledPlugins ?? {})) {
      if (isEnabled === true) console.log(pluginId);
    }
  ' "$claudeHome/settings.json")"; then
    recordFailedUpgrade plugin enabled unknown unknown
    return 0
  fi
  [[ -n "$enabledPlugins" ]] || return 0
  while IFS= read -r pluginId; do
    enabledPluginIds["$pluginId"]=1
    marketplaceName="${pluginId##*@}"
    [[ -z "${refreshedMarketplaces[$marketplaceName]:-}" ]] || continue
    refreshedMarketplaces["$marketplaceName"]=1
    if claude plugin marketplace update "$marketplaceName" >/dev/null 2>&1; then
      continue
    fi
    failedMarketplaces["$marketplaceName"]=1
  done <<< "$enabledPlugins"
  if ! pluginListing="$(claude plugin list --json --available 2>/dev/null)"; then
    while IFS= read -r pluginId; do
      recordFailedUpgrade plugin "$pluginId" unknown unknown
    done <<< "$enabledPlugins"
    return 0
  fi
  if ! parsedPlugins="$(node -e '
    const filesystem = require("node:fs");
    const path = require("node:path");
    const listing = JSON.parse(filesystem.readFileSync(0, "utf8"));
    const marketplacesDirectory = process.argv[1];
    const readJsonIfPresent = filePath => {
      try {
        return JSON.parse(filesystem.readFileSync(filePath, "utf8"));
      } catch {
        return undefined;
      }
    };
    const resolveAvailableVersion = pluginId => {
      const separatorIndex = pluginId.lastIndexOf("@");
      const pluginName = pluginId.slice(0, separatorIndex);
      const checkoutDirectory = path.join(marketplacesDirectory, pluginId.slice(separatorIndex + 1));
      const marketplace = readJsonIfPresent(path.join(checkoutDirectory, ".claude-plugin", "marketplace.json"));
      const marketplaceEntry = marketplace?.plugins?.find(plugin => plugin.name === pluginName);
      if (marketplaceEntry?.version) return marketplaceEntry.version;
      if (marketplaceEntry?.source && typeof marketplaceEntry.source === "object") return "unversioned";
      if (typeof marketplaceEntry?.source !== "string") return undefined;
      const pluginManifest = readJsonIfPresent(path.join(checkoutDirectory, marketplaceEntry.source, ".claude-plugin", "plugin.json"));
      if (pluginManifest && !pluginManifest.version) return "unversioned";
      return pluginManifest?.version;
    };
    for (const entry of listing.installed) {
      if (entry.readFromFolder) continue;
      console.log([entry.id, entry.version || "unknown", resolveAvailableVersion(entry.id) || "unknown"].join("\t"));
    }
  ' "$claudeHome/plugins/marketplaces" <<< "$pluginListing")"; then
    while IFS= read -r pluginId; do
      recordFailedUpgrade plugin "$pluginId" unknown unknown
    done <<< "$enabledPlugins"
    return 0
  fi
  while IFS=$'\t' read -r pluginId installedVersion availableVersion; do
    [[ -n "$pluginId" && -n "${enabledPluginIds[$pluginId]:-}" ]] || continue
    marketplaceName="${pluginId##*@}"
    if [[ -n "${failedMarketplaces[$marketplaceName]:-}" ]]; then
      continue
    fi
    if [[ "$availableVersion" == unversioned ]]; then
      areAllUpgradesApproved || continue
      if claude plugin update "$pluginId" >/dev/null 2>&1; then
        noteInstalled "$pluginId" "updated"
        continue
      fi
      recordFailedUpgrade plugin "$pluginId" "$installedVersion" unknown
      continue
    fi
    if [[ "$installedVersion" == unknown || "$availableVersion" == unknown ]]; then
      recordFailedUpgrade plugin "$pluginId" "$installedVersion" "$availableVersion"
      continue
    fi
    versionIsNewer "$installedVersion" "$availableVersion" || continue
    if shouldHoldUpgrade "$installedVersion" "$availableVersion"; then
      recordHeldUpgrade plugin "$pluginId" "$installedVersion" "$availableVersion"
      continue
    fi
    if claude plugin update "$pluginId" >/dev/null 2>&1; then
      noteInstalled "$pluginId" "upgraded from $installedVersion to $availableVersion"
      continue
    fi
    recordFailedUpgrade plugin "$pluginId" "$installedVersion" "$availableVersion"
  done <<< "$parsedPlugins"
  while IFS= read -r pluginId; do
    marketplaceName="${pluginId##*@}"
    [[ -n "${failedMarketplaces[$marketplaceName]:-}" ]] || continue
    recordFailedUpgrade plugin "$pluginId" unknown unknown
  done <<< "$enabledPlugins"
}

upgradeEnabledClaudePlugins

finishTopic
