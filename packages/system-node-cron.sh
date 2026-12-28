# shellcheck shell=bash

cronTableRecords() {
  awk -v table="$1" -v tableKind="$2" -v tableHome="$3" -v passwdPath="$4" "$commandWordsAwk"'
    function withVariables(text,    expanded, token, name) {
      expanded = ""
      while (match(text, /\$(\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Za-z_][A-Za-z0-9_]*)/)) {
        token = substr(text, RSTART, RLENGTH)
        name = token
        gsub(/[${}]/, "", name)
        if (name in tableVariables) token = tableVariables[name]
        if (name in shellVariables) token = shellVariables[name]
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
    function withUnknownPartsInherited(searchPath,    parts, partCount, partIndex, resolved) {
      partCount = split(searchPath, parts, ":")
      resolved = ""
      for (partIndex = 1; partIndex <= partCount; partIndex++) {
        if (parts[partIndex] ~ /[$]/) parts[partIndex] = jobPath
        resolved = resolved (partIndex > 1 ? ":" : "") parts[partIndex]
      }
      return resolved
    }
    function printCommands(jobName, commandText,    commands, commandCount, commandIndex, command, commandPath, name, value, isExport, words, wordList, target, assignedCount, assignedNames, assignedValues, assignedIndex) {
      commandCount = split(commandText, commands, /[;&|()`]+/)
      for (commandIndex = 1; commandIndex <= commandCount; commandIndex++) {
        command = withHome(withVariables(commands[commandIndex]))
        commandPath = ""
        assignedCount = 0
        isExport = sub(/^[ \t]*export[ \t]+/, "", command)
        while (match(command, /^[ \t]*[A-Za-z_][A-Za-z0-9_]*=/)) {
          name = substr(command, RSTART, RLENGTH)
          gsub(/[ \t=]/, "", name)
          command = substr(command, RSTART + RLENGTH)
          match(command, /^("[^"]*"?|\047[^\047]*\047?|[^ \t]*)/)
          value = substr(command, RSTART, RLENGTH)
          command = substr(command, RSTART + RLENGTH)
          gsub(/["\047]/, "", value)
          if (name == "PATH") commandPath = withUnknownPartsInherited(value)
          assignedNames[++assignedCount] = name
          assignedValues[assignedCount] = value
        }
        if (isExport || command ~ /^[ \t]*$/) {
          if (commandPath != "") jobPath = commandPath
          for (assignedIndex = 1; assignedIndex <= assignedCount; assignedIndex++) shellVariables[assignedNames[assignedIndex]] = assignedValues[assignedIndex]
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
      scheduleFields["anacron"] = 3
      scheduleFields["script"] = 0
      cronPath = "/usr/bin:/bin"
      if (tableKind in scheduleFields) {
        cronPath = "/usr/local/sbin:/usr/local/bin:/sbin:/bin:/usr/sbin:/usr/bin"
        tableHome = homeOf["root"]
      }
      jobPath = cronPath
      workingFolder = "/"
    }
    tableKind == "spool" {
      if (!match($0, /^[^:]*:/)) next
      account = substr($0, 1, RLENGTH - 1)
      $0 = substr($0, RLENGTH + 1)
      sub(/.*\//, "", account)
      if (account != spoolAccount) {
        spoolAccount = account
        table = "crontab of " account
        tableHome = homeOf[account]
        cronPath = "/usr/bin:/bin"
        lineBase = NR - 1
        split("", tableVariables)
      }
    }
    tableKind == "script" && NR == 1 {
      printf "%s\037\037%s\037%s\n", table, cronPath, table
      if ($0 !~ /^#![ \t]*([^ \t]*\/)?(env[ \t]+(-[^ \t]*[ \t]+)*)?([^ \t]*\/)?(a|ba|da|k|mk|z)?sh([ \t]|$)/) exit
    }
    /^[ \t]*(#|$)/ { next }
    tableKind != "script" && match($0, /^[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*=/) {
      name = substr($0, RSTART, RLENGTH)
      gsub(/[ \t=]/, "", name)
      value = substr($0, RSTART + RLENGTH)
      sub(/^[ \t]+/, "", value)
      sub(/[ \t]+$/, "", value)
      if (value ~ /^".*"$/ || value ~ /^\047.*\047$/) value = substr(value, 2, length(value) - 2)
      tableVariables[name] = value
      if (name == "PATH") cronPath = value
      if (name != "PATH") printf "%s line %d\037\037%s\037%s\n", table, NR - lineBase, cronPath, withWords("", value)
      next
    }
    {
      commandText = $0
      fieldCount = (tableKind in scheduleFields) ? scheduleFields[tableKind] : ($0 ~ /^[ \t]*@/ ? 1 : 5) + (tableKind == "system")
      for (fieldIndex = 1; fieldIndex <= fieldCount; fieldIndex++) {
        match(commandText, /^[ \t]*[^ \t]*/)
        account = substr(commandText, RSTART, RLENGTH)
        commandText = substr(commandText, RSTART + RLENGTH)
      }
      gsub(/[ \t]/, "", account)
      jobHome = tableKind == "system" ? homeOf[account] : tableHome
      if ("HOME" in tableVariables) jobHome = tableVariables["HOME"]
      if (tableKind != "script") {
        jobPath = cronPath
        workingFolder = jobHome
        split("", shellVariables)
      }
      printCommands(table " line " (NR - lineBase), commandText)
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

spoolCronRecords() {
  local spoolFolder
  local spoolListing
  local awkPath
  isDarwin && return 0
  spoolFolder="$(sandboxRedirectedPath "${DOTFILES_CRON_SPOOL_PATH:-}" /var/spool/cron)"
  [[ -d "$spoolFolder" ]] || return 0
  isRoot || passwordlessSudoWorks || return 1
  awkPath="$(resolveSystemCommand awk)" || return 1
  spoolListing="$(runPackageManagerCommand find "$spoolFolder" -mindepth 1 -maxdepth 2 -type f \
    \( -path "$spoolFolder/crontabs/*" -o ! -path "$spoolFolder/*/*" \) ! -name "$(id -un)" \
    -exec "$awkPath" '{ print FILENAME ":" $0 }' {} + 2>/dev/null)" || return 1
  cronTableRecords "" spool "" "$1" <<< "$spoolListing"
}

cronJobPaths() {
  local cronDirectory
  local tableFolder
  local tablePath
  local tableKind
  accountCronRecords || return 1
  cronDirectory="$(sandboxRedirectedPath "${DOTFILES_ETC_PATH:-}" /etc)"
  spoolCronRecords "$cronDirectory/passwd" || return 1
  for tableFolder in "$cronDirectory"/cron.{d,hourly,daily,weekly,monthly}; do
    [[ ! -e "$tableFolder" ]] || [[ -r "$tableFolder" && -x "$tableFolder" ]] || return 1
  done
  for tablePath in "$cronDirectory/crontab" "$cronDirectory/anacrontab" "$cronDirectory"/cron.{d,hourly,daily,weekly,monthly}/*; do
    [[ -f "$tablePath" ]] || continue
    [[ -r "$tablePath" ]] || return 1
    tableKind=script
    [[ "$tablePath" != "$cronDirectory/anacrontab" ]] || tableKind=anacron
    [[ "$tablePath" != "$cronDirectory/crontab" && "$tablePath" != "$cronDirectory"/cron.d/* ]] || tableKind=system
    cronTableRecords "$tablePath" "$tableKind" "" "$cronDirectory/passwd" "$tablePath" || return 1
  done
  return 0
}
