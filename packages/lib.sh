
upgradePythonPackage() {
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  local pythonCommand="$1"
  local packageName="$2"
  local outdatedPackages
  local parsedPackages
  local outdatedName
  local installedVersion
  local availableVersion
  local queryArguments=(list --outdated --format=json)
  local upgradeArguments=(install --quiet --no-input --upgrade)
  if ! isDarwin; then
    queryArguments+=(--user)
    upgradeArguments+=(--user --break-system-packages)
  fi
  if ((hasQueriedPythonUpgrades == 0)); then
    hasQueriedPythonUpgrades=1
    if ! outdatedPackages="$("$pythonCommand" -m pip "${queryArguments[@]}" 2>/dev/null)"; then
      hasPythonUpgradeQueryFailed=1
    fi
    if ((hasPythonUpgradeQueryFailed == 0)); then
      if ! parsedPackages="$(node -e '
        for (const entry of JSON.parse(require("node:fs").readFileSync(0, "utf8"))) {
          console.log([entry.name.toLowerCase().replace(/[-_.]+/g, "-"), entry.version, entry.latest_version].join("\t"));
        }
      ' <<< "$outdatedPackages")"; then
        hasPythonUpgradeQueryFailed=1
      fi
      while IFS=$'\t' read -r outdatedName installedVersion availableVersion; do
        [[ -n "$outdatedName" ]] || continue
        outdatedPythonVersions["$outdatedName"]="$installedVersion $availableVersion"
      done <<< "${parsedPackages:-}"
    fi
  fi
  if ((hasPythonUpgradeQueryFailed == 1)); then
    recordFailedUpgrade pip "$packageName" unknown unknown
    return 0
  fi
  local normalizedName="${packageName,,}"
  normalizedName="${normalizedName//_/-}"
  normalizedName="${normalizedName//./-}"
  [[ -n "${outdatedPythonVersions[$normalizedName]:-}" ]] || return 0
  read -r installedVersion availableVersion <<< "${outdatedPythonVersions[$normalizedName]}"
  if shouldHoldUpgrade "$installedVersion" "$availableVersion"; then
    recordHeldUpgrade pip "$packageName" "$installedVersion" "$availableVersion"
    return 0
  fi
  if "$pythonCommand" -m pip "${upgradeArguments[@]}" "$packageName==$availableVersion" </dev/null >/dev/null 2>&1; then
    noteInstalled "$packageName" "upgraded from $installedVersion to $availableVersion"
    return 0
  fi
  recordFailedUpgrade pip "$packageName" "$installedVersion" "$availableVersion"
}

removeAptPackageWithoutDependents() {
  local packageName="$1"
  local logPath="$2"
  local additionalRemovalPackages=()
  local removalPlan
  if ! removalPlan="$(runPackageManagerCommand apt-get -o DPkg::Lock::Timeout="$dpkgLockWaitSeconds" -s remove "$packageName" 2>&1)"; then
    printf '%s\n' "$removalPlan" >> "$logPath"
    return 1
  fi
  printf '%s\n' "$removalPlan" >> "$logPath"
  mapfile -t additionalRemovalPackages < <(
    awk -v wantedPackage="$packageName" \
      '$1 == "Remv" { split($2, packageParts, ":"); if (packageParts[1] != wantedPackage) print $2 }' \
      <<< "$removalPlan"
  )
  if ((${#additionalRemovalPackages[@]} > 0)); then
    printf 'refusing to remove %s because apt would also remove: %s\n' \
      "$packageName" "${additionalRemovalPackages[*]}" >> "$logPath"
    return 1
  fi
  runPackageManagerCommand apt-get -o DPkg::Lock::Timeout="$dpkgLockWaitSeconds" \
    remove -y "$packageName" >> "$logPath" 2>&1
}

nodeMajorVersion() {
  local versionText
  if ! versionText="$(node -v 2>/dev/null)"; then
    return 1
  fi
  versionText="${versionText#v}"
  versionText="${versionText%%.*}"
  if [[ ! "$versionText" =~ ^[0-9]+$ ]]; then
    return 1
  fi
  printf '%s\n' "$versionText"
}
