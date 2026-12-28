miseNodeServesThisPath() {
  local miseNodeShim="${MISE_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/mise}/shims/node"
  [[ "$inheritedNodePath" == "$miseNodeShim" ]] && (cd -- "$HOME" && "$miseNodeShim" -v) >/dev/null 2>&1
}

retireHomebrewNode() {
  local brewCommand
  local uninstallOutput
  brewCommand="$(brewCommandPath)" || return 0
  "$brewCommand" list --formula node >/dev/null 2>&1 || return 0
  systemNodeStrandsNoService "$(homebrewPrefix)/bin/node" || return 0
  noteStarting "Homebrew node" "brew uninstall node"
  if uninstallOutput="$("$brewCommand" uninstall node 2>&1)"; then
    noteApplied "Homebrew node" "removed, mise serves node"
    return 0
  fi
  if grep -q 'Refusing to uninstall' <<< "$uninstallOutput"; then
    notePresent "Homebrew node" "kept, other formulas depend on it"
    return 0
  fi
  noteWarned "Homebrew node" "brew uninstall failed: ${uninstallOutput##*$'\n'}"
}

nodeSourceAptFiles() {
  local candidatePath
  local signingKeyPath
  for candidatePath in "$(aptSourcesDirectory)/nodesource.list" "$(aptSourcesDirectory)/nodesource.sources"; do
    [[ -e "$candidatePath" ]] || continue
    printf '%s\n' "$candidatePath"
    signingKeyPath="$(grep -oiE 'signed-by[:=] *[^] ]*nodesource\.gpg' "$candidatePath" | sed -E 's/^[^:=]*[:=] *//' | head -n 1)"
    [[ -n "$signingKeyPath" && -e "$signingKeyPath" ]] && printf '%s\n' "$signingKeyPath"
  done
  for candidatePath in "$(aptKeyringsDirectory)/nodesource.gpg" "$(aptPreferencesDirectory)/nodejs"; do
    [[ -e "$candidatePath" ]] && printf '%s\n' "$candidatePath"
  done
  return 0
}

retireNodeSourceNode() {
  local nodejsPackage
  local leftoverFiles=()
  local removalLog
  nodejsPackage="$(dpkg-query -W -f='${Status}\t${Version}' nodejs 2>/dev/null)" || nodejsPackage=""
  [[ "$nodejsPackage" == "install ok installed"*nodesource* ]] || nodejsPackage=""
  mapfile -t leftoverFiles < <(nodeSourceAptFiles)
  [[ -n "$nodejsPackage" || ${#leftoverFiles[@]} -gt 0 ]] || return 0
  if [[ -n "$nodejsPackage" ]] && ! systemNodeStrandsNoService "$(sandboxRedirectedPath "${DOTFILES_SYSTEM_NODE_PATH:-}" /usr/bin/node)"; then
    return 0
  fi
  if ! canInstallSystemPackages; then
    noteWarned "NodeSource node" "apt-get needs root or sudo to retire it"
    return 0
  fi
  removalLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-nodesource-removal.XXXXXX")"
  noteStarting "NodeSource node" "apt-get remove nodejs"
  if [[ -n "$nodejsPackage" ]] && ! removeAptPackageWithoutDependents nodejs "$removalLog"; then
    noteWarned "NodeSource node" "kept: $(lastLogLine "$removalLog")"
    rm -f -- "$removalLog"
    return 0
  fi
  rm -f -- "$removalLog"
  if ((${#leftoverFiles[@]} > 0)) && ! runPackageManagerCommand rm -f -- "${leftoverFiles[@]}"; then
    noteWarned "NodeSource node" "could not remove its apt source"
    return 0
  fi
  forgetPackageIndexRefresh
  noteApplied "NodeSource node" "removed with its apt source, mise serves node"
}

pathFromEnvironmentFiles() {
  local environmentFile
  local filePath=""
  local assignedPath
  local systemEnvironmentFile
  systemEnvironmentFile="$(sandboxRedirectedPath "${DOTFILES_ETC_PATH:-}" /etc)/environment"
  for environmentFile in "$@"; do
    [[ "$environmentFile" == "$systemEnvironmentFile" ]] && continue
    [[ -e "$environmentFile" ]] || continue
    [[ -r "$environmentFile" ]] || return 1
    assignedPath="$(sed -n 's/^[[:space:]]*PATH=//p' "$environmentFile" | tail -n 1)"
    assignedPath="${assignedPath#[\"\']}"
    [[ -n "$assignedPath" ]] && filePath="${assignedPath%[\"\']}"
  done
  printf '%s\n' "$filePath"
}

systemdServicePaths() {
  local showOutput
  local serviceName
  local servicePath
  local serviceProgram
  local joinedFiles
  local environmentFiles
  local filePath
  showOutput="$(systemctl "$@" show --all -p Id -p Environment -p EnvironmentFiles -p ExecStart '*.service' 2>/dev/null)" || return 1
  while IFS=$'\x1f' read -r serviceName servicePath serviceProgram joinedFiles; do
    [[ -n "$serviceName" ]] || continue
    IFS=$'\x1e' read -r -a environmentFiles <<< "$joinedFiles"
    filePath="$(pathFromEnvironmentFiles "${environmentFiles[@]}")" || return 1
    printf '%s\x1f%s\x1f%s\n' "$serviceName" "${filePath:-$servicePath}" "$serviceProgram"
  done < <(awk 'BEGIN { RS = ""; FS = "\n" } {
    serviceName = ""; servicePath = ""; serviceProgram = ""; joinedFiles = ""
    for (i = 1; i <= NF; i++) {
      line = $i
      if (line ~ /^Id=/) serviceName = substr(line, 4)
      if (line ~ /^Environment=/) {
        if (match(line, /(=| )"PATH=[^"]*"/)) { servicePath = substr(line, RSTART, RLENGTH); sub(/^(=| )"PATH=/, "", servicePath); sub(/"$/, "", servicePath) }
        else if (match(line, /(=| )PATH=[^ ]*/)) { servicePath = substr(line, RSTART, RLENGTH); sub(/^(=| )PATH=/, "", servicePath) }
      }
      if (line ~ /^EnvironmentFiles=/) { environmentFile = substr(line, 18); sub(/ \(ignore_errors=[a-z]+\)$/, "", environmentFile); joinedFiles = joinedFiles (joinedFiles == "" ? "" : "\036") environmentFile }
      if (line ~ /^ExecStart=/ && match(line, /path=[^ ;]*/)) serviceProgram = substr(line, RSTART + 5, RLENGTH - 5)
    }
    if (serviceName != "") printf "%s\037%s\037%s\037%s\n", serviceName, servicePath, serviceProgram, joinedFiles
  }' <<< "$showOutput")
}

launchAgentPaths() {
  local plistPath
  local agentPath
  local agentProgram
  command -v plutil >/dev/null 2>&1 || return 0
  for plistPath in "$HOME"/Library/LaunchAgents/*.plist; do
    [[ -f "$plistPath" ]] || continue
    agentPath="$(plutil -extract EnvironmentVariables.PATH raw -o - "$plistPath" 2>/dev/null)" || agentPath=""
    agentProgram="$(plutil -extract ProgramArguments.0 raw -o - "$plistPath" 2>/dev/null)" || agentProgram=""
    printf '%s\x1f%s\x1f%s\n' "${plistPath##*/}" "$agentPath" "$agentProgram"
  done
}

cronTableRecords() {
  awk -v table="$1" -v quote="'" '
    BEGIN {
      cronPath = "/usr/bin:/bin"
      edgeCharacters = " \t;&|()<>{}:`\"" quote
      edge = "[" edgeCharacters "]"
      nodePathPattern = "/[^" edgeCharacters "]*/node(" edge "|$)"
      bareNodePattern = "(^|" edge ")node(" edge "|$)"
      inlinePathPattern = "(^|" edge ")PATH=[^ \t;&|()<>`]*"
    }
    /^[ \t]*(#|$)/ { next }
    /^[ \t]*PATH[ \t]*=/ {
      cronPath = $0
      sub(/^[ \t]*PATH[ \t]*=[ \t]*/, "", cronPath)
      sub(/[ \t]+$/, "", cronPath)
      if (cronPath ~ /^".*"$/ || cronPath ~ ("^" quote ".*" quote "$")) cronPath = substr(cronPath, 2, length(cronPath) - 2)
      next
    }
    {
      jobName = table " line " NR
      unscanned = $0
      while (match(unscanned, nodePathPattern)) {
        nodePath = substr(unscanned, RSTART, RLENGTH)
        sub(edge "$", "", nodePath)
        printf "%s\037\037%s\n", jobName, nodePath
        unscanned = substr(unscanned, RSTART + RLENGTH)
      }
      if ($0 !~ bareNodePattern) next
      printf "%s\037%s\037\n", jobName, cronPath
      unscanned = $0
      while (match(unscanned, inlinePathPattern)) {
        inlinePath = substr(unscanned, RSTART, RLENGTH)
        sub(/^.*PATH=/, "", inlinePath)
        gsub("[\"" quote "]", "", inlinePath)
        printf "%s\037%s\037\n", jobName, inlinePath
        unscanned = substr(unscanned, RSTART + RLENGTH)
      }
    }' "${@:2}"
}

accountCronRecords() {
  local accountTable
  command -v crontab >/dev/null 2>&1 || return 0
  if ! accountTable="$(crontab -l 2>&1)"; then
    [[ "$accountTable" == *"no crontab for "* ]]
    return
  fi
  cronTableRecords crontab <<< "$accountTable" || return 1
}

cronJobPaths() {
  local cronDirectory
  local tablePath
  accountCronRecords || return 1
  cronDirectory="$(sandboxRedirectedPath "${DOTFILES_ETC_PATH:-}" /etc)"
  [[ ! -e "$cronDirectory/cron.d" ]] || [[ -r "$cronDirectory/cron.d" && -x "$cronDirectory/cron.d" ]] || return 1
  for tablePath in "$cronDirectory/crontab" "$cronDirectory"/cron.d/*; do
    [[ -f "$tablePath" ]] || continue
    [[ -r "$tablePath" ]] || return 1
    cronTableRecords "$tablePath" "$tablePath" || return 1
  done
  return 0
}

folderMayHold() {
  local folder="$1"
  local pattern
  shift
  [[ -e "$folder" ]] || return 1
  [[ -r "$folder" && -x "$folder" ]] || return 0
  for pattern in "$@"; do
    compgen -G "$folder/$pattern" > /dev/null && return 0
  done
  return 1
}

userScopeHoldsNoServices() {
  local runtimeRoot
  local unitDirectories
  local unitDirectory
  local autostartFolder
  runtimeRoot="$(dirname -- "$(dirname -- "$(sandboxRedirectedPath "${DOTFILES_SYSTEMD_RUNTIME_PATH:-}" /run/systemd/system)")")"
  [[ -e "$runtimeRoot/user/$(id -u)" ]] && return 1
  unitDirectories="$(systemd-analyze --user unit-paths 2>/dev/null)" || return 1
  while IFS= read -r unitDirectory; do
    case "$unitDirectory" in
      /usr/lib/systemd/user | /lib/systemd/user | /usr/share/systemd/user) continue ;;
    esac
    folderMayHold "$unitDirectory" '*.service' '*service.d' '*.wants/*.service' '*.requires/*.service' '*.upholds/*.service' &&
      return 1
  done <<< "$unitDirectories"
  for autostartFolder in "$HOME/.config/autostart" "${XDG_CONFIG_HOME:-$HOME/.config}/autostart"; do
    folderMayHold "$autostartFolder" '*.desktop' && return 1
  done
  return 0
}

pinnedServicePaths() {
  cronJobPaths || return 1
  if isDarwin; then
    launchAgentPaths
    return 0
  fi
  command -v systemctl >/dev/null 2>&1 || return 0
  [[ -d "$(sandboxRedirectedPath "${DOTFILES_SYSTEMD_RUNTIME_PATH:-}" /run/systemd/system)" ]] || return 0
  systemdServicePaths || return 1
  systemdServicePaths --user || userScopeHoldsNoServices
}

servicesStrandedByRetiring() {
  local retiredNode="$1"
  local servicePaths
  local serviceName
  local servicePath
  local serviceProgram
  local resolvedNode
  servicePaths="$(pinnedServicePaths)" || return 1
  while IFS=$'\x1f' read -r serviceName servicePath serviceProgram; do
    [[ -n "$serviceName" ]] || continue
    if [[ -n "$serviceProgram" && "$serviceProgram" -ef "$retiredNode" ]]; then
      printf '%s\n' "$serviceName"
      continue
    fi
    [[ -n "$servicePath" ]] || continue
    resolvedNode="$(PATH="$servicePath" type -P node)" || continue
    [[ "$resolvedNode" -ef "$retiredNode" ]] && printf '%s\n' "$serviceName"
  done <<< "$servicePaths"
  return 0
}

systemNodeStrandsNoService() {
  local retiredNode="$1"
  local strandedServices
  [[ -e "$retiredNode" ]] || return 0
  if ! strandedServices="$(servicesStrandedByRetiring "$retiredNode")"; then
    noteWarned "system node" "kept, could not read which services or cron jobs reach it"
    return 1
  fi
  [[ -z "$strandedServices" ]] && return 0
  strandedServices="$(awk '!named[$0]++' <<< "$strandedServices")"
  noteWarned "system node" "kept, these reach $retiredNode before mise's shims: ${strandedServices//$'\n'/, }"
  return 1
}

retireSystemNode() {
  local manager
  miseNodeServesThisPath || return 0
  manager="$(detectPackageManager)" || return 0
  [[ "$manager" == brew ]] && retireHomebrewNode
  [[ "$manager" == apt-get ]] && retireNodeSourceNode
  return 0
}
