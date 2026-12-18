#!/usr/bin/env bash

if [[ -z "${dotfilesRepo:-}" ]]; then
  # shellcheck source=../script/lib/context.sh
  source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../script/lib" && pwd)/context.sh"
  requireAliasResolvesToRepo
fi
# shellcheck source=../script/lib/packages.sh
source "$dotfilesRepo/script/lib/packages.sh"
source "$dotfilesRepo/packages/lib.sh"
# shellcheck source=../script/lib/apt.sh
source "$dotfilesRepo/script/lib/apt.sh"
# shellcheck source=./flatpak.sh
source "$dotfilesRepo/packages/flatpak.sh"

packagesDirectory="$dotfilesRepo/packages"
nodeSourceMajor=22
minimumClaudeCodeVersion=2.1.284
imageStillMountedStatus=2
enabledPackageGroups=()
declare -A installedNpmPackages=()
# A group this file never asks about installs nothing, so a typo has to be named out loud.
knownPackageGroups=(
  system-tools
  node
  claude-code
  agy
  flatpaks
  casks
  dmgs
  npm-globals
  python-tools
  apt-packages
)

packageGroupIsKnown() {
  local candidateGroup="$1"
  local knownGroup
  for knownGroup in "${knownPackageGroups[@]}"; do
    if [[ "$knownGroup" == "$candidateGroup" ]]; then
      return 0
    fi
  done
  return 1
}

readEnabledPackageGroups() {
  if [[ -z "${profileName:-}" ]]; then
    noteWarned "package groups" "no profile resolved, nothing installed"
    return 1
  fi
  local groupsPath="$dotfilesRepo/profiles/$profileName/packages.txt"
  if [[ ! -f "$groupsPath" ]]; then
    noteWarned "package groups" "no profiles/$profileName/packages.txt, nothing installed"
    return 1
  fi
  mapfile -t enabledPackageGroups < <(readPackageList "$groupsPath")
  if ((${#enabledPackageGroups[@]} == 0)); then
    noteWarned "package groups" "profiles/$profileName/packages.txt lists none"
    return 1
  fi
  local listedGroup
  for listedGroup in "${enabledPackageGroups[@]}"; do
    if ! packageGroupIsKnown "$listedGroup"; then
      noteWarned "package groups" "no such group in this topic: $listedGroup"
    fi
  done
  noteDetail "package groups" "${enabledPackageGroups[*]}"
}

packageGroupEnabled() {
  local wantedGroup="$1"
  local enabledGroup
  for enabledGroup in ${enabledPackageGroups[@]+"${enabledPackageGroups[@]}"}; do
    if [[ "$enabledGroup" == "$wantedGroup" ]]; then
      return 0
    fi
  done
  return 1
}

reportGithubAuthStatus() {
  refreshSessionPath
  if ! command -v gh >/dev/null 2>&1; then
    return 0
  fi
  if gh auth status >/dev/null 2>&1; then
    notePresent "GitHub auth" "logged in"
    return 0
  fi
  noteWarned "GitHub auth" "run gh auth login"
}

nodeSourceSetupUrl() {
  local manager="$1"
  if [[ "$manager" == "dnf" ]]; then
    printf 'https://rpm.nodesource.com/setup_%s.x\n' "$nodeSourceMajor"
    return 0
  fi
  printf 'https://deb.nodesource.com/setup_%s.x\n' "$nodeSourceMajor"
}

# The NodeSource nodejs package conflicts with the distro npm and apt will not resolve it.
installNodeSourcePackage() {
  local manager="$1"
  local logPath="$2"
  if installSystemPackages "$manager" nodejs; then
    return 0
  fi
  if [[ "$manager" != "apt-get" ]]; then
    return 1
  fi
  if ! grep -qi 'conflict' "$logPath"; then
    return 1
  fi
  printf 'retrying without the distro npm package\n' >> "$logPath"
  if ! removeAptPackageWithoutDependents npm "$logPath"; then
    return 1
  fi
  installSystemPackages "$manager" nodejs
}

installNodeJs() {
  local manager
  local setupLog
  refreshSessionPath
  if nodeIsCurrentEnough; then
    notePresent "Node.js" "already installed"
    if [[ -n "${DOTFILES_UPGRADE:-}" ]] && manager="$(detectPackageManager)" && [[ "$manager" == brew ]]; then
      upgradeBrewPackage formula node
    fi
    return 0
  fi
  if ! manager="$(detectPackageManager)"; then
    noteWarned "Node.js" "no supported package manager, install manually"
    return 0
  fi
  if [[ "$manager" != "apt-get" && "$manager" != "dnf" ]]; then
    installPackageTool "Node.js" "node" "node"
    return 0
  fi
  if ! canInstallSystemPackages; then
    noteWarned "Node.js" "$manager needs root or sudo, install manually"
    return 0
  fi
  noteStarting "Node.js" "installing Node $nodeSourceMajor from NodeSource"
  setupLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-nodesource.XXXXXX")"
  waitForPackageManagerLock
  if ! installFromVendorScript "Node.js" bash "$(nodeSourceSetupUrl "$manager")" "$setupLog" 1; then
    rm -f -- "$setupLog"
    return 0
  fi
  forgetPackageIndexRefresh
  if ! withPackageInstallLog "$setupLog" installNodeSourcePackage "$manager" "$setupLog"; then
    noteWarned "Node.js" "NodeSource install failed: $(lastLogLine "$setupLog")"
    rm -f -- "$setupLog"
    return 0
  fi
  rm -f -- "$setupLog"
  refreshSessionPath
  if nodeIsCurrentEnough; then
    noteInstalled "Node.js" "Node $(nodeMajorVersion) installed"
    return 0
  fi
  noteWarned "Node.js" "still older than Node $minimumNodeMajor.$minimumNodeMinor, upgrade manually"
}

installClaudeCode() {
  refreshSessionPath
  persistUserLocalBinOnPath
  if command -v claude >/dev/null 2>&1; then
    local installedClaudeVersion
    local updateLog
    installedClaudeVersion="$(claude --version 2>/dev/null || true)"
    installedClaudeVersion="${installedClaudeVersion%% *}"
    if isVersionAtLeast "$installedClaudeVersion" "$minimumClaudeCodeVersion"; then
      notePresent "Claude Code" "already installed"
      return 0
    fi
    noteStarting "Claude Code" "upgrading from ${installedClaudeVersion:-unknown}"
    updateLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-claude-update.XXXXXX")"
    if ! claude update > "$updateLog" 2>&1; then
      noteWarned "Claude Code" "update failed: $(lastLogLine "$updateLog")"
      rm -f -- "$updateLog"
      return 0
    fi
    rm -f -- "$updateLog"
    installedClaudeVersion="$(claude --version 2>/dev/null || true)"
    installedClaudeVersion="${installedClaudeVersion%% *}"
    if isVersionAtLeast "$installedClaudeVersion" "$minimumClaudeCodeVersion"; then
      noteInstalled "Claude Code" "$installedClaudeVersion installed"
      return 0
    fi
    noteWarned "Claude Code" "still older than $minimumClaudeCodeVersion, upgrade manually"
    return 0
  fi
  noteStarting "Claude Code" "running native installer"
  local installerLog
  installerLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-claude-install.XXXXXX")"
  if ! installFromVendorScript "Claude Code" bash https://claude.ai/install.sh "$installerLog"; then
    rm -f -- "$installerLog"
    return 0
  fi
  rm -f -- "$installerLog"
  refreshSessionPath
  if command -v claude >/dev/null 2>&1; then
    noteInstalled "Claude Code" "installed"
    return 0
  fi
  noteWarned "Claude Code" "not on PATH yet, open a new shell"
}

installAgy() {
  refreshSessionPath
  persistUserLocalBinOnPath
  if agy --version >/dev/null 2>&1; then
    notePresent "agy" "already installed"
    return 0
  fi
  # The vendor script refuses to overwrite an existing agy, so a partial copy from an interrupted install must go first.
  rm -f -- "$HOME/.local/bin/agy"
  noteStarting "agy" "running native installer"
  local installerLog
  installerLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-agy-install.XXXXXX")"
  if ! installFromVendorScript "agy" bash https://antigravity.google/cli/install.sh "$installerLog"; then
    rm -f -- "$installerLog"
    return 0
  fi
  rm -f -- "$installerLog"
  refreshSessionPath
  if agy --version >/dev/null 2>&1; then
    noteInstalled "agy" "installed"
    return 0
  fi
  noteWarned "agy" "not on PATH yet, open a new shell"
}

installProfileFlatpaks() {
  local appId
  local label
  while read -r appId label; do
    if [[ -z "$appId" || -z "$label" ]]; then
      continue
    fi
    installFlatpakApp "$label" "$appId"
  done < <(readPackageList "$packagesDirectory/flatpaks.txt")
}

caskIsInstalledOrItsAppBundleIsAlreadyInPlace() {
  local brewCommand="$1"
  local caskToken="$2"
  local bundleName="$3"
  if "$brewCommand" list --cask "$caskToken" >/dev/null 2>&1; then
    return 0
  fi
  [[ -d "$(applicationsDirectory)/$bundleName" ]]
}

installProfileCasks() {
  local brewCommand
  local caskToken
  local bundleName
  if ! isDarwin; then
    notePresent "casks" "skipped, requires macOS"
    return 0
  fi
  brewCommand="$(brewCommandPath || true)"
  if [[ -z "$brewCommand" ]]; then
    noteWarned "casks" "Homebrew not on PATH, install manually"
    return 0
  fi
  while read -r caskToken bundleName; do
    if [[ -z "$caskToken" || -z "$bundleName" ]]; then
      continue
    fi
    if caskIsInstalledOrItsAppBundleIsAlreadyInPlace "$brewCommand" "$caskToken" "$bundleName"; then
      notePresent "$caskToken" "already installed"
      upgradeBrewPackage cask "$caskToken"
      continue
    fi
    noteStarting "$caskToken" "installing via Homebrew"
    if installSystemPackages brew --cask "$caskToken"; then
      noteInstalled "$caskToken" "installed"
      continue
    fi
    noteWarned "$caskToken" "Homebrew install failed"
  done < <(readPackageList "$packagesDirectory/casks.txt")
}

installedBundleNumericVersion() {
  local bundlePath="$1"
  local installedVersion
  installedVersion="$(defaults read "$bundlePath/Contents/Info" CFBundleShortVersionString 2>/dev/null || true)"
  if [[ ! "$installedVersion" =~ ^[0-9]+(\.[0-9]+)* ]]; then
    return 1
  fi
  printf '%s\n' "${BASH_REMATCH[0]}"
}

replaceBundleFromImage() {
  local imageBundlePath="$1"
  local bundlePath="$2"
  local stagedBundlePath="$bundlePath.dotfiles-staged"
  rm -rf -- "$stagedBundlePath"
  if ! ditto "$imageBundlePath" "$stagedBundlePath"; then
    rm -rf -- "$stagedBundlePath"
    return 1
  fi
  rm -rf -- "$bundlePath"
  mv -- "$stagedBundlePath" "$bundlePath"
}

downloadDmgMatchingPinnedHash() {
  local appLabel="$1"
  local dmgUrl="$2"
  local pinnedSha256="$3"
  local dmgPath="$4"
  local outputLog="$5"
  local downloadedSha256
  if ! curl -fsSL "$dmgUrl" -o "$dmgPath" >>"$outputLog" 2>&1; then
    noteWarned "$appLabel" "download failed: $(lastLogLine "$outputLog")"
    return 1
  fi
  downloadedSha256="$(shasum -a 256 "$dmgPath" | cut -d ' ' -f 1)"
  if [[ "$downloadedSha256" != "$pinnedSha256" ]]; then
    noteWarned "$appLabel" "sha256 mismatch, not installed: got $downloadedSha256"
    return 1
  fi
}

copyBundleFromVerifiedDmg() {
  local appLabel="$1"
  local dmgUrl="$2"
  local pinnedSha256="$3"
  local bundleName="$4"
  local workDirectory="$5"
  local dmgPath="$workDirectory/image.dmg"
  local mountPoint="$workDirectory/mount"
  local outputLog="$workDirectory/output.log"
  local replaceStatus=0
  if ! downloadDmgMatchingPinnedHash "$appLabel" "$dmgUrl" "$pinnedSha256" "$dmgPath" "$outputLog"; then
    return 1
  fi
  if ! hdiutil attach -nobrowse -readonly -mountpoint "$mountPoint" "$dmgPath" >>"$outputLog" 2>&1; then
    noteWarned "$appLabel" "mount failed: $(lastLogLine "$outputLog")"
    return 1
  fi
  replaceBundleFromImage "$mountPoint/$bundleName" "$(applicationsDirectory)/$bundleName" >>"$outputLog" 2>&1 \
    || replaceStatus=$?
  if ! hdiutil detach "$mountPoint" -quiet >>"$outputLog" 2>&1 \
    && ! hdiutil detach "$mountPoint" -force -quiet >>"$outputLog" 2>&1; then
    noteWarned "$appLabel" "could not unmount $mountPoint, left in place"
    return "$imageStillMountedStatus"
  fi
  if ((replaceStatus != 0)); then
    noteWarned "$appLabel" "copy into $(applicationsDirectory) failed: $(lastLogLine "$outputLog")"
    return 1
  fi
}

installPinnedDmgApp() {
  local pinnedVersion="$1"
  local dmgUrl="$2"
  local pinnedSha256="$3"
  local bundleName="$4"
  local appLabel="${bundleName%.app}"
  local bundlePath
  local installedVersion
  local workDirectory
  local copyStatus=0
  bundlePath="$(applicationsDirectory)/$bundleName"
  if [[ -d "$bundlePath" ]]; then
    if ! installedVersion="$(installedBundleNumericVersion "$bundlePath")"; then
      noteWarned "$appLabel" "installed version unreadable, left alone"
      return 0
    fi
    if isVersionAtLeast "$installedVersion" "$pinnedVersion"; then
      notePresent "$appLabel" "already installed"
      return 0
    fi
  fi
  noteStarting "$appLabel" "installing $pinnedVersion from its DMG"
  workDirectory="$(mktemp -d "${TMPDIR:-/tmp}/dotfiles-dmg.XXXXXX")"
  copyBundleFromVerifiedDmg "$appLabel" "$dmgUrl" "$pinnedSha256" "$bundleName" "$workDirectory" \
    || copyStatus=$?
  if ((copyStatus == imageStillMountedStatus)); then
    return 0
  fi
  if ((copyStatus == 0)); then
    noteInstalled "$appLabel" "installed $pinnedVersion"
  fi
  rm -rf -- "$workDirectory" || noteWarned "$appLabel" "could not remove $workDirectory"
}

installProfileDmgApps() {
  local pinnedVersion
  local dmgUrl
  local pinnedSha256
  local bundleName
  if ! isDarwin; then
    notePresent "dmgs" "skipped, requires macOS"
    return 0
  fi
  if ! command -v curl >/dev/null 2>&1; then
    noteWarned "dmgs" "curl not on PATH, install manually"
    return 0
  fi
  while read -r pinnedVersion dmgUrl pinnedSha256 bundleName; do
    if [[ -z "$bundleName" ]]; then
      continue
    fi
    installPinnedDmgApp "$pinnedVersion" "$dmgUrl" "$pinnedSha256" "$bundleName"
  done < <(readPackageList "$packagesDirectory/dmgs.txt")
}

npmToolingIsReady() {
  refreshSessionPath
  if ! command -v npm >/dev/null 2>&1; then
    noteWarned "npm" "not on PATH, skipping packages"
    return 1
  fi
  ensureUserNpmPrefix
  return 0
}

refreshInstalledNpmPackages() {
  installedNpmPackages=()
  local packageName
  local installedVersion
  while IFS=$'\t' read -r packageName installedVersion; do
    installedNpmPackages["$packageName"]="$installedVersion"
  done < <(listGlobalNpmPackages)
}

npmPackageIsInstalled() {
  local wantedName="$1"
  [[ -n "${installedNpmPackages[$wantedName]+installed}" ]]
}

incompleteNpmInstallStateName() {
  printf 'npm-%s-incomplete-pending\n' "${1//\//%}"
}

listedNpmPackageVersion() {
  listGlobalNpmPackages | awk -F '\t' -v wantedName="$1" '$1 == wantedName { print $2 }'
}

installNpmGlobalEntry() {
  local packageEntry="$1"
  local installedVersion="${2:-}"
  local upgradeSource="${3:-}"
  local packageName
  local packageSource
  local installLog
  local failureReason
  local incompleteStateName
  packageName="$(npmPackageName "$packageEntry")"
  incompleteStateName="$(incompleteNpmInstallStateName "$packageName")"
  packageSource="$(npmPackageSource "$packageEntry")"
  local installDescription="npm install -g $packageSource"
  if [[ -n "$installedVersion" ]]; then
    packageSource="${upgradeSource:-$packageName@latest}"
    installDescription="upgrading from $installedVersion; npm install -g $packageSource"
  fi
  noteStarting "$packageName" "$installDescription"
  installLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-npm-install.XXXXXX")"
  if installGlobalNpmPackage "$packageSource" > "$installLog" 2>&1; then
    rm -f -- "$installLog"
    noteInstalled "$packageName" "installed"
    if readDotfilesState "$incompleteStateName" > /dev/null; then
      clearDotfilesState "$incompleteStateName"
    fi
    return 0
  fi
  if grep -q '^failed optional dependency ' "$installLog"; then
    writeDotfilesState "$incompleteStateName" "$(listedNpmPackageVersion "$packageName")"
  fi
  # A package published for one platform only is a fact about the package, not a failure.
  if grep -q "EBADPLATFORM" "$installLog"; then
    rm -f -- "$installLog"
    notePresent "$packageName" "not published for this platform"
    return 0
  fi
  failureReason="$(npmFailureReason "$installLog")"
  rm -f -- "$installLog"
  noteWarned "$packageName" "npm install failed: $failureReason"
  return 1
}

declare -A latestNpmVersions=()
hasQueriedNpmUpgrades=0
hasNpmUpgradeQueryFailed=0

queryNpmUpgrades() {
  ((hasQueriedNpmUpgrades == 0)) || return 0
  hasQueriedNpmUpgrades=1
  local outdatedPackages
  local queryStatus=0
  local parsedPackages
  local packageName
  local availableVersion
  outdatedPackages="$(npm outdated -g --json 2>/dev/null)" || queryStatus=$?
  if ((queryStatus > 1)); then
    hasNpmUpgradeQueryFailed=1
    return 0
  fi
  if ! parsedPackages="$(node -e '
    const outdatedPackages = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    if (outdatedPackages.error) process.exit(1);
    for (const [packageName, entry] of Object.entries(outdatedPackages)) {
      console.log([packageName, entry.latest].join("\t"));
    }
  ' <<< "$outdatedPackages")"; then
    hasNpmUpgradeQueryFailed=1
    return 0
  fi
  while IFS=$'\t' read -r packageName availableVersion; do
    [[ -n "$packageName" ]] || continue
    latestNpmVersions["$packageName"]="$availableVersion"
  done <<< "$parsedPackages"
}

upgradeNpmGlobal() {
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  local packageName="$1"
  local installedVersion="$2"
  local availableVersion
  queryNpmUpgrades
  if ((hasNpmUpgradeQueryFailed == 1)); then
    recordFailedUpgrade npm "$packageName" "$installedVersion" unknown
    return 0
  fi
  [[ -n "${latestNpmVersions[$packageName]:-}" ]] || return 0
  if ! availableVersion="$(npm view "$packageName@latest" version --json=false 2>/dev/null)" || [[ ! "$availableVersion" =~ ^[0-9] ]]; then
    recordFailedUpgrade npm "$packageName" "$installedVersion" unknown
    return 0
  fi
  versionIsNewer "$installedVersion" "$availableVersion" || return 0
  if shouldHoldUpgrade "$installedVersion" "$availableVersion"; then
    recordHeldUpgrade npm "$packageName" "$installedVersion" "$availableVersion"
    return 0
  fi
  if installNpmGlobalEntry "$packageName" "$installedVersion" "$packageName@$availableVersion"; then
    return 0
  fi
  recordFailedUpgradeAlreadyWarned npm "$packageName" "$installedVersion" "$availableVersion"
}

repairIncompleteNpmInstall() {
  local packageEntry="$1"
  local incompleteVersion="$2"
  local packageName
  local packageSource
  local recordedVersion
  packageName="$(npmPackageName "$packageEntry")"
  recordedVersion="$(readDotfilesState "$(incompleteNpmInstallStateName "$packageName")")" || return 0
  [[ "$recordedVersion" == "$incompleteVersion" ]] || return 0
  if [[ "${installedNpmPackages[$packageName]}" != "$incompleteVersion" ]]; then
    clearDotfilesState "$(incompleteNpmInstallStateName "$packageName")"
    return 0
  fi
  packageSource="$(npmPackageSource "$packageEntry")"
  if [[ "$packageSource" == "$packageName"* ]]; then
    packageSource="$packageName@$incompleteVersion"
  fi
  if installNpmGlobalEntry "$packageEntry" "$incompleteVersion" "$packageSource"; then
    return 0
  fi
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  recordFailedUpgradeAlreadyWarned npm "$packageName" "$incompleteVersion" "$incompleteVersion"
}

ensureNpmGlobals() {
  local summaryLabel="$1"
  shift
  local wantedEntries=("$@")
  local pendingEntries=()
  local packageEntry
  local packageName
  local minimumVersion
  local installedVersion
  local incompleteVersion
  if ((${#wantedEntries[@]} == 0)); then
    noteWarned "$summaryLabel" "no packages listed"
    return 0
  fi
  refreshInstalledNpmPackages
  for packageEntry in "${wantedEntries[@]}"; do
    packageName="$(npmPackageName "$packageEntry")"
    if ! npmPackageIsInstalled "$packageName"; then
      pendingEntries+=("$packageEntry")
      continue
    fi
    minimumVersion="$(npmPackageMinimumVersion "$packageEntry")"
    if [[ -n "$minimumVersion" ]] && ! isVersionAtLeast "${installedNpmPackages[$packageName]}" "$minimumVersion"; then
      pendingEntries+=("$packageEntry")
      continue
    fi
    incompleteVersion="$(readDotfilesState "$(incompleteNpmInstallStateName "$packageName")")" || incompleteVersion=""
    upgradeNpmGlobal "$packageName" "${installedNpmPackages[$packageName]}"
    if [[ -n "$incompleteVersion" ]]; then
      repairIncompleteNpmInstall "$packageEntry" "$incompleteVersion"
    fi
  done
  if ((${#pendingEntries[@]} == 0)); then
    notePresent "$summaryLabel" "all ${#wantedEntries[@]} present"
    return 0
  fi
  for packageEntry in "${pendingEntries[@]}"; do
    packageName="$(npmPackageName "$packageEntry")"
    installedVersion=""
    if npmPackageIsInstalled "$packageName"; then
      installedVersion="${installedNpmPackages[$packageName]:-unknown}"
    fi
    if installNpmGlobalEntry "$packageEntry" "$installedVersion"; then
      continue
    fi
    if [[ -n "${DOTFILES_UPGRADE:-}" && -n "$installedVersion" ]]; then
      recordFailedUpgradeAlreadyWarned npm "$packageName" "$installedVersion" latest
    fi
  done
}

installProfileAptPackages() {
  local manager
  local packageName
  local installedPackageName
  local installedPackageStatus
  local -A installedAptPackages=()
  local missingPackageNames=()
  manager="$(detectPackageManager)" || manager=""
  if [[ "$manager" != apt-get ]]; then
    notePresent "apt packages" "skipped, requires apt"
    return 0
  fi
  while IFS=$'\t' read -r installedPackageName installedPackageStatus; do
    [[ "$installedPackageStatus" == "install ok installed" ]] && installedAptPackages["$installedPackageName"]=1
  done < <(dpkg-query -W -f='${Package}\t${Status}\n' 2>/dev/null)
  while read -r packageName; do
    [[ -n "${installedAptPackages[$packageName]:-}" ]] || missingPackageNames+=("$packageName")
  done < <(readProfilePackageList apt-packages.txt)
  if ((${#missingPackageNames[@]} == 0)); then
    notePresent "apt packages" "already installed"
    return 0
  fi
  if ! canInstallSystemPackages; then
    noteWarned "apt packages" "apt-get needs root or sudo for ${missingPackageNames[*]}"
    return 0
  fi
  noteStarting "apt packages" "installing ${missingPackageNames[*]}"
  if installSystemPackagesLogged apt-get "${missingPackageNames[@]}"; then
    noteInstalled "apt packages" "${missingPackageNames[*]}"
    return 0
  fi
  noteWarned "apt packages" "install of ${missingPackageNames[*]} failed: ${lastPackageInstallFailure:-see apt output}"
}

readProfilePackageList() {
  local listName="$1"
  readPackageList "$packagesDirectory/$listName"
  [[ -n "${profileName:-}" ]] || return 0
  local profileListPath="$dotfilesRepo/profiles/$profileName/$listName"
  [[ -f "$profileListPath" ]] || return 0
  readPackageList "$profileListPath"
}

installWantedNpmGlobals() {
  local wantedEntries=()
  mapfile -t wantedEntries < <(readProfilePackageList npm-globals.txt)
  ensureNpmGlobals "packages" ${wantedEntries[@]+"${wantedEntries[@]}"}
}

removeRetiredNpmGlobals() {
  local retiredNames=()
  local presentNames=()
  local packageName
  mapfile -t retiredNames < <(readProfilePackageList npm-globals-remove.txt)
  refreshInstalledNpmPackages
  for packageName in ${retiredNames[@]+"${retiredNames[@]}"}; do
    if npmPackageIsInstalled "$packageName"; then
      presentNames+=("$packageName")
    fi
  done
  if ((${#presentNames[@]} == 0)); then
    notePresent "npm removals" "none present"
    return 0
  fi
  for packageName in "${presentNames[@]}"; do
    noteStarting "$packageName" "npm uninstall -g"
    if npm uninstall -g "$packageName" --loglevel=error >/dev/null 2>&1; then
      noteApplied "$packageName" "removed"
      continue
    fi
    noteWarned "$packageName" "npm uninstall failed"
  done
}

removeRetiredNpmState() {
  local retiredRelativePaths=()
  local relativePath
  mapfile -t retiredRelativePaths < <(readProfilePackageList npm-state-remove.txt)
  for relativePath in ${retiredRelativePaths[@]+"${retiredRelativePaths[@]}"}; do
    if [[ "$relativePath" == /* || "/$relativePath/" == */../* ]]; then
      noteWarned "~/$relativePath" "refused a path outside the home directory"
      continue
    fi
    if [[ ! -e "$HOME/$relativePath" && ! -L "$HOME/$relativePath" ]]; then
      continue
    fi
    if rm -rf -- "${HOME:?}/$relativePath"; then
      noteApplied "~/$relativePath" "retired state removed"
      continue
    fi
    noteWarned "~/$relativePath" "could not remove retired state"
  done
}

# PEP 668 marks many distro Python installs as externally managed, so retry in the user site.
ensurePythonPackage() {
  local pythonCommand="$1"
  local moduleName="$2"
  local packageName="$3"
  if "$pythonCommand" -c "import $moduleName" >/dev/null 2>&1; then
    notePresent "$packageName" "already installed"
    upgradePythonPackage "$pythonCommand" "$packageName"
    return 0
  fi
  noteStarting "$packageName" "pip install"
  if "$pythonCommand" -m pip install --quiet --no-input "$packageName" </dev/null >/dev/null 2>&1; then
    noteInstalled "$packageName" "installed"
    return 0
  fi
  if isDarwin; then
    noteWarned "$packageName" "pip install failed"
    return 0
  fi
  if "$pythonCommand" -m pip install --quiet --no-input --user --break-system-packages \
    "$packageName" </dev/null >/dev/null 2>&1; then
    noteInstalled "$packageName" "installed"
    return 0
  fi
  noteWarned "$packageName" "pip install failed"
}

removeRetiredPythonTools() {
  local pythonCommand="$1"
  local packageName
  local installedLocation
  local uninstallCommand
  while read -r packageName; do
    installedLocation="$("$pythonCommand" -m pip show "$packageName" 2>/dev/null | sed -n 's/^Location: //p')"
    [[ "$installedLocation" == "$HOME"/* ]] || continue
    noteStarting "$packageName" "pip uninstall"
    uninstallCommand=("$pythonCommand" -m pip uninstall --yes --quiet "$packageName")
    if "${uninstallCommand[@]}" </dev/null >/dev/null 2>&1; then
      noteApplied "$packageName" "removed"
      continue
    fi
    if ! isDarwin && "${uninstallCommand[@]}" --break-system-packages </dev/null >/dev/null 2>&1; then
      noteApplied "$packageName" "removed"
      continue
    fi
    noteWarned "$packageName" "pip uninstall failed"
  done < <(readPackageList "$packagesDirectory/python-tools-remove.txt")
}

pythonToolsEnvironmentNeedsRebuild() {
  local environmentPython="$1/bin/python3"
  local interpreterItWouldBeBuiltFrom="$2"
  if [[ ! -x "$environmentPython" ]]; then
    return 0
  fi
  if pythonBasePrefixIsHomebrew "$environmentPython"; then
    return 1
  fi
  pythonBasePrefixIsHomebrew "$interpreterItWouldBeBuiltFrom"
}

installPythonTools() {
  local pythonCommand
  local pythonToolsEnvironment="$HOME/.local/share/dotfiles/python-tools"
  local homebrewPython
  local moduleName
  local packageName
  if ! pythonCommand="$(pythonCommandName)"; then
    noteWarned "python" "not on PATH, skipping pip tools"
    return 0
  fi
  if isDarwin; then
    if homebrewPython="$(homebrewPythonCommand)"; then
      pythonCommand="$homebrewPython"
    fi
    if pythonToolsEnvironmentNeedsRebuild "$pythonToolsEnvironment" "$pythonCommand"; then
      noteStarting "Python tools" "creating isolated environment"
      if ! "$pythonCommand" -m venv --clear "$pythonToolsEnvironment"; then
        noteWarned "Python tools" "could not create isolated environment"
        return 0
      fi
      noteInstalled "Python tools" "isolated environment created"
    fi
    pythonCommand="$pythonToolsEnvironment/bin/python3"
    PATH="$pythonToolsEnvironment/bin:$PATH"
    export PATH
    hash -r 2>/dev/null || true
  fi
  while read -r moduleName packageName; do
    if [[ -z "$moduleName" || -z "$packageName" ]]; then
      continue
    fi
    ensurePythonPackage "$pythonCommand" "$moduleName" "$packageName"
  done < <(readPackageList "$packagesDirectory/python-tools.txt")
  removeRetiredPythonTools "$pythonCommand"
}

# The nightly converge has no sudo, so apt upgrades run from the root apt-daily-upgrade timer through unattended-upgrades.
ensureUnattendedUpgrades() {
  local manager
  local stagedPath
  local writeStatus=0
  if ! manager="$(detectPackageManager)" || [[ "$manager" != "apt-get" ]]; then
    return 0
  fi
  installPackageTool "unattended-upgrades" "unattended-upgrade" "unattended-upgrades"
  stagedPath="$(mktemp "${TMPDIR:-/tmp}/dotfiles-apt-conf.XXXXXX")"
  cp -- "$packagesDirectory/apt/52dotfiles-unattended-upgrades" "$stagedPath"
  installRootFileIfChanged "apt auto-upgrades" "$stagedPath" \
    "$(aptConfDirectory)/52dotfiles-unattended-upgrades" || writeStatus=$?
  if ((writeStatus == 2)); then
    noteApplied "apt auto-upgrades" "every origin, no reboot"
    return 0
  fi
  if ((writeStatus == 0)); then
    notePresent "apt auto-upgrades" "up to date"
  fi
}

# Per-user flatpaks need no root, so the nightly converge owns their upgrade; it runs before the launcher copies so they take the new exports.
upgradeUserFlatpaks() {
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  command -v flatpak >/dev/null 2>&1 || return 0
  local activeCommitsBefore
  activeCommitsBefore="$(flatpak list --user --columns=application,active 2>/dev/null || true)"
  if ! flatpak update --user -y --noninteractive </dev/null >/dev/null 2>&1; then
    recordFailedUpgrade flatpak user unknown unknown
    return 0
  fi
  if [[ "$(flatpak list --user --columns=application,active 2>/dev/null || true)" == "$activeCommitsBefore" ]]; then
    notePresent "flatpaks" "up to date"
    return 0
  fi
  noteInstalled "flatpaks" "updated"
}

if ! readEnabledPackageGroups; then
  finishTopic
fi

if packageGroupEnabled "system-tools"; then
  writeSection "Tools"
  installPackageTool "git" "git" "git"
  installPackageTool "ripgrep" "rg" "ripgrep"
  installPackageTool "ffmpeg" "ffmpeg" "ffmpeg"
  installPackageTool "Bash completion" "bash_completion" "bash-completion"
  ensureAptKeyedRepository "GitHub CLI repo" \
    https://cli.github.com/packages/githubcli-archive-keyring.gpg githubcli-archive-keyring.gpg \
    github-cli.sources https://cli.github.com/packages stable main gh gh
  installPackageTool "GitHub CLI" "gh" "gh" "https://cli.github.com"
  installPackageTool "Python" "python3" "python"
  ensureUnattendedUpgrades
  reportGithubAuthStatus
fi

if packageGroupEnabled "node"; then
  installNodeJs
fi

if packageGroupEnabled "claude-code"; then
  installClaudeCode
fi

if packageGroupEnabled "agy"; then
  installAgy
fi

if packageGroupEnabled "flatpaks"; then
  writeSection "Desktop apps"
  upgradeUserFlatpaks
  installProfileFlatpaks
fi

if packageGroupEnabled "casks"; then
  writeSection "Desktop apps"
  installProfileCasks
fi

if packageGroupEnabled "dmgs"; then
  writeSection "Desktop apps"
  installProfileDmgApps
fi

if packageGroupEnabled "npm-globals"; then
  writeSection "npm globals"
  if npmToolingIsReady; then
    installWantedNpmGlobals
    removeRetiredNpmGlobals
  fi
  removeRetiredNpmState
fi

if packageGroupEnabled "python-tools"; then
  writeSection "Python tools"
  installPythonTools
fi

if packageGroupEnabled "apt-packages"; then
  writeSection "apt packages"
  installProfileAptPackages
fi

finishTopic
