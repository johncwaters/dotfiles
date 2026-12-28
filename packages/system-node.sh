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
  local pathOrigin=""
  local assignedPath
  for environmentFile in "$@"; do
    [[ -e "$environmentFile" ]] || continue
    [[ -r "$environmentFile" ]] || return 1
    assignedPath="$(sed -n 's/^[[:space:]]*PATH=//p' "$environmentFile" | tail -n 1)"
    assignedPath="${assignedPath#[\"\']}"
    [[ -n "$assignedPath" ]] || continue
    filePath="${assignedPath%[\"\']}"
    pathOrigin="$environmentFile"
  done
  printf '%s\x1f%s\n' "$filePath" "$pathOrigin"
}

commandWordsAwk='
  BEGIN { wordEdge = "[ \t\n;&|()<>{}:`\"\047]" }
  function withWords(joinedWords, commandText, workingFolder,    wordCount, splitWords, wordIndex, word) {
    wordCount = split(commandText, splitWords, wordEdge "+")
    for (wordIndex = 1; wordIndex <= wordCount; wordIndex++) {
      word = splitWords[wordIndex]
      sub(/^[^\/]*=/, "", word)
      sub(/^-+\//, "/", word)
      if (workingFolder != "" && word ~ /\// && word !~ /^[\/$]/) word = workingFolder "/" word
      if (word != "") joinedWords = joinedWords (joinedWords == "" ? "" : "\036") word
    }
    return joinedWords
  }
'

systemdServicePaths() {
  local showOutput
  local environmentOutput
  local managerPath=""
  local managerPathPattern=$'(^|\n)PATH=([^\n]*)'
  local systemEnvironmentFile
  local serviceName
  local servicePath
  local serviceWords
  local joinedFiles
  local environmentFiles
  local environmentPath
  local filePath
  local pathOrigin
  local pinnedPath
  showOutput="$(systemctl "$@" show --all -p Id -p Environment -p EnvironmentFiles -p ExecStart '*.service' 2>/dev/null)" || return 1
  environmentOutput="$(systemctl "$@" show-environment 2>/dev/null)" || return 1
  [[ "$environmentOutput" =~ $managerPathPattern ]] && managerPath="${BASH_REMATCH[2]}"
  if [[ "$managerPath" == "\$'"*"'" ]]; then
    managerPath="${managerPath#\$\'}"
    managerPath="${managerPath%\'}"
    printf -v managerPath '%b' "${managerPath//\\\'/\'}"
  fi
  systemEnvironmentFile="$(sandboxRedirectedPath "${DOTFILES_ETC_PATH:-}" /etc)/environment"
  while IFS=$'\x1f' read -r serviceName servicePath serviceWords joinedFiles; do
    [[ -n "$serviceName" ]] || continue
    environmentPath=""
    if [[ -n "$joinedFiles" ]]; then
      IFS=$'\x1e' read -r -a environmentFiles <<< "$joinedFiles"
      environmentPath="$(pathFromEnvironmentFiles "${environmentFiles[@]}")" || return 1
    fi
    IFS=$'\x1f' read -r filePath pathOrigin <<< "$environmentPath"
    pinnedPath="${filePath:-$servicePath}"
    [[ -n "$filePath" && "$pathOrigin" == "$systemEnvironmentFile" ]] && pinnedPath=""
    printf '%s\x1f%s\x1f%s\x1f%s\n' "$serviceName" "$pinnedPath" "${filePath:-${servicePath:-$managerPath}}" "$serviceWords"
  done < <(awk "$commandWordsAwk"'BEGIN { RS = ""; FS = "\n" } {
    serviceName = ""; servicePath = ""; serviceWords = ""; joinedFiles = ""
    for (i = 1; i <= NF; i++) {
      line = $i
      if (line ~ /^Id=/) serviceName = substr(line, 4)
      if (line ~ /^Environment=/) {
        if (match(line, /(=| )"PATH=[^"]*"/)) { servicePath = substr(line, RSTART, RLENGTH); sub(/^(=| )"PATH=/, "", servicePath); sub(/"$/, "", servicePath) }
        else if (match(line, /(=| )PATH=[^ ]*/)) { servicePath = substr(line, RSTART, RLENGTH); sub(/^(=| )PATH=/, "", servicePath) }
      }
      if (line ~ /^EnvironmentFiles=/) { environmentFile = substr(line, 18); sub(/ \(ignore_errors=[a-z]+\)$/, "", environmentFile); joinedFiles = joinedFiles (joinedFiles == "" ? "" : "\036") environmentFile }
      if (line !~ /^ExecStart=/) continue
      unscanned = line
      while ((fieldStart = index(unscanned, "path=")) > 0) {
        unscanned = substr(unscanned, fieldStart + 5)
        fieldEnd = index(unscanned, " ; argv[]=")
        if (fieldEnd == 0) break
        serviceWords = withWords(serviceWords, substr(unscanned, 1, fieldEnd - 1))
        unscanned = substr(unscanned, fieldEnd + 10)
        fieldEnd = match(unscanned, / ; (ignore_errors|flags)=/)
        if (fieldEnd == 0) fieldEnd = length(unscanned) + 1
        serviceWords = withWords(serviceWords, substr(unscanned, 1, fieldEnd - 1))
        unscanned = substr(unscanned, fieldEnd)
      }
    }
    if (serviceName != "") printf "%s\037%s\037%s\037%s\n", serviceName, servicePath, serviceWords, joinedFiles
  }' <<< "$showOutput")
}

launchAgentPaths() {
  local plistPath
  command -v plutil >/dev/null 2>&1 || return 0
  for plistPath in "$HOME"/Library/LaunchAgents/*.plist; do
    [[ -f "$plistPath" ]] || continue
    printf '\037plist %s\n' "${plistPath##*/}"
    plutil -convert xml1 -o - "$plistPath" 2>/dev/null || true
  done | awk "$commandWordsAwk"'
    function flush() { if (agentName != "") printf "%s\037%s\037%s\037%s\n", agentName, agentPath, agentPath, agentWords }
    function unescaped(text) { gsub(/&lt;/, "<", text); gsub(/&gt;/, ">", text); gsub(/&quot;/, "\"", text); gsub(/&apos;/, "\047", text); gsub(/&amp;/, "\\&", text); return text }
    /^\037plist / { flush(); agentName = substr($0, 8); agentPath = ""; agentWords = ""; depth = 0; listKey = ""; openString = ""; split("", keyAt); next }
    openString != "" { openString = openString "\n" $0; if ($0 !~ /<\/string>/) next; $0 = openString; openString = "" }
    /<string>/ && !/<\/string>/ { openString = $0; next }
    /<dict>/ { depth++; next }
    /<\/dict>/ { depth--; next }
    /<array>/ { listKey = keyAt[depth]; next }
    /<\/array>/ { listKey = ""; next }
    match($0, /<key>.*<\/key>/) { keyAt[depth] = unescaped(substr($0, RSTART + 5, RLENGTH - 11)); next }
    match($0, /<string>.*<\/string>/) {
      value = unescaped(substr($0, RSTART + 8, RLENGTH - 17))
      if (depth == 1 && (listKey == "ProgramArguments" || (listKey == "" && keyAt[1] == "Program"))) agentWords = withWords(agentWords, value)
      if (depth == 2 && keyAt[1] == "EnvironmentVariables" && keyAt[2] == "PATH") agentPath = value
    }
    END { flush() }'
}

cronTableRecords() {
  awk -v table="$1" -v tableKind="$2" -v tableHome="$3" -v passwdPath="$4" "$commandWordsAwk"'
    function withVariables(text,    expanded, token, name) {
      expanded = ""
      while (match(text, /\$(\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Za-z_][A-Za-z0-9_]*)/)) {
        token = substr(text, RSTART, RLENGTH)
        name = token
        gsub(/[${}]/, "", name)
        if (name in tableVariables) token = tableVariables[name]
        if (name == "HOME" && jobHome != "") token = jobHome
        if (name == "PATH") token = jobPath
        expanded = expanded substr(text, 1, RSTART - 1) token
        text = substr(text, RSTART + RLENGTH)
      }
      return expanded text
    }
    function withHome(text,    expanded, matched, tildeAt) {
      if (jobHome == "") return text
      expanded = ""
      while (match(text, /(^|[ \t=:])~(\/|[ \t]|$)/)) {
        matched = substr(text, RSTART, RLENGTH)
        tildeAt = index(matched, "~")
        expanded = expanded substr(text, 1, RSTART - 1) substr(matched, 1, tildeAt - 1) jobHome substr(matched, tildeAt + 1)
        text = substr(text, RSTART + RLENGTH)
      }
      return expanded text
    }
    function printCommands(jobName, commandText,    commands, commandCount, commandIndex, command, commandPath, name, value, isExport, words, wordList, workingFolder, target) {
      workingFolder = jobHome
      commandCount = split(commandText, commands, /[;&|()`]+/)
      for (commandIndex = 1; commandIndex <= commandCount; commandIndex++) {
        command = withHome(withVariables(commands[commandIndex]))
        commandPath = ""
        isExport = sub(/^[ \t]*export[ \t]+/, "", command)
        while (match(command, /^[ \t]*[A-Za-z_][A-Za-z0-9_]*=/)) {
          name = substr(command, RSTART, RLENGTH)
          gsub(/[ \t=]/, "", name)
          command = substr(command, RSTART + RLENGTH)
          match(command, /^("[^"]*"?|\047[^\047]*\047?|[^ \t]*)/)
          value = substr(command, RSTART, RLENGTH)
          command = substr(command, RSTART + RLENGTH)
          gsub(/["\047]/, "", value)
          if (name == "PATH") commandPath = value
        }
        if (isExport || command ~ /^[ \t]*$/) {
          if (commandPath != "") jobPath = commandPath
          continue
        }
        words = withWords("", command, workingFolder)
        split(words, wordList, "\036")
        if (wordList[1] == "cd") {
          target = wordList[2] == "" ? jobHome : wordList[2]
          if (target !~ /^\// && workingFolder != "") target = workingFolder "/" target
          workingFolder = target ~ /^\// ? target : ""
          continue
        }
        printf "%s\037\037%s\037%s\n", jobName, (commandPath == "" ? jobPath : commandPath), words
      }
    }
    BEGIN {
      while (passwdPath != "" && (getline account < passwdPath) > 0) {
        split(account, accountFields, ":")
        homeOf[accountFields[1]] = accountFields[6]
      }
      cronPath = "/usr/bin:/bin"
    }
    /^[ \t]*(#|$)/ { next }
    match($0, /^[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*=/) {
      name = substr($0, RSTART, RLENGTH)
      gsub(/[ \t=]/, "", name)
      value = substr($0, RSTART + RLENGTH)
      sub(/^[ \t]+/, "", value)
      sub(/[ \t]+$/, "", value)
      if (value ~ /^".*"$/ || value ~ /^\047.*\047$/) value = substr(value, 2, length(value) - 2)
      tableVariables[name] = value
      if (name == "PATH") cronPath = value
      if (name != "PATH") printf "%s line %d\037\037%s\037%s\n", table, NR, cronPath, withWords("", value)
      next
    }
    {
      commandText = $0
      fieldCount = ($0 ~ /^[ \t]*@/ ? 1 : 5) + (tableKind == "system")
      for (fieldIndex = 1; fieldIndex <= fieldCount; fieldIndex++) {
        match(commandText, /^[ \t]*[^ \t]*/)
        account = substr(commandText, RSTART, RLENGTH)
        commandText = substr(commandText, RSTART + RLENGTH)
      }
      gsub(/[ \t]/, "", account)
      jobHome = tableKind == "system" ? homeOf[account] : tableHome
      if ("HOME" in tableVariables) jobHome = tableVariables["HOME"]
      jobPath = cronPath
      printCommands(table " line " NR, commandText)
    }' "${@:5}"
}

accountCronRecords() {
  local accountTable
  command -v crontab >/dev/null 2>&1 || return 0
  if ! accountTable="$(crontab -l 2>&1)"; then
    [[ "$accountTable" == *"no crontab for "* ]]
    return
  fi
  cronTableRecords crontab account "$HOME" "" <<< "$accountTable" || return 1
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
    cronTableRecords "$tablePath" system "" "$cronDirectory/passwd" "$tablePath" || return 1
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

findOnPath() {
  local searchPath="$2"
  local word="$3"
  local directory
  local directories=()
  printf -v "$1" '%s' ""
  if [[ "$word" == /* ]]; then
    [[ -f "$word" ]] && [[ -x "$word" || ! -r "$word" ]] || return 1
    printf -v "$1" '%s' "$word"
    return 0
  fi
  [[ -n "$word" && "$word" != */* ]] || return 1
  IFS=: read -r -a directories <<< "$searchPath"
  for directory in "${directories[@]}"; do
    [[ -n "$directory" && -f "$directory/$word" ]] && [[ -x "$directory/$word" || ! -r "$directory/$word" ]] || continue
    printf -v "$1" '%s' "$directory/$word"
    return 0
  done
  return 1
}

wordRunsRetiredNode() {
  local retiredNode="$1"
  local searchPath="$2"
  local wordPath
  local interpreterPath
  local scriptMarker=""
  local interpreterLine=""
  local interpreterWords=()
  local interpreterWord
  findOnPath wordPath "$searchPath" "$3" || return 1
  [[ "$wordPath" -ef "$retiredNode" ]] && return 0
  [[ -r "$wordPath" ]] || return 2
  read -r -n 2 scriptMarker < "$wordPath" || true
  [[ "$scriptMarker" == '#!' ]] || return 1
  read -r interpreterLine < "$wordPath" || true
  read -r -a interpreterWords <<< "${interpreterLine#\#!}"
  ((${#interpreterWords[@]} > 0)) || return 1
  [[ "${interpreterWords[0]}" -ef "$retiredNode" ]] && return 0
  [[ "${interpreterWords[0]##*/}" == env ]] || return 1
  for interpreterWord in "${interpreterWords[@]:1}"; do
    [[ "$interpreterWord" == -* || "$interpreterWord" == *=* ]] && continue
    findOnPath interpreterPath "$searchPath" "$interpreterWord" || return 1
    [[ "$interpreterPath" -ef "$retiredNode" ]]
    return
  done
  return 1
}

servicesStrandedByRetiring() {
  local retiredNode="$1"
  local servicePaths
  local jobName
  local pinnedPath
  local searchPath
  local joinedWords
  local jobWords=()
  local wordIndex
  local wordStatus
  servicePaths="$(pinnedServicePaths)" || return 1
  while IFS=$'\x1f' read -r jobName pinnedPath searchPath joinedWords; do
    [[ -n "$jobName" ]] || continue
    if [[ -n "$pinnedPath" ]] && wordRunsRetiredNode "$retiredNode" "$pinnedPath" node; then
      printf '%s\n' "$jobName"
      continue
    fi
    IFS=$'\x1e' read -r -a jobWords <<< "$joinedWords"
    for wordIndex in "${!jobWords[@]}"; do
      wordStatus=0
      wordRunsRetiredNode "$retiredNode" "$searchPath" "${jobWords[wordIndex]}" || wordStatus=$?
      ((wordStatus == 2 && wordIndex == 0)) && return 1
      ((wordStatus == 0)) || continue
      printf '%s\n' "$jobName"
      break
    done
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
