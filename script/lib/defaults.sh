
plistBuddyCommand() {
  trustedPlatformTestPath "${DOTFILES_TEST_PLISTBUDDY:-}" || printf '/usr/libexec/PlistBuddy\n'
}

defaultsInScope() {
  local hostScope="$1"
  shift
  if [[ "$hostScope" == "currentHost" ]]; then
    defaults -currentHost "$@"
    return
  fi
  defaults "$@"
}

# plutil splits key paths on dots, and the modifier mapping key is full of them.
printLiveDefaultsValue() {
  local hostScope="$1"
  local domainName="$2"
  local valueKey="$3"
  local exportedDomainPath
  local printStatus=0
  exportedDomainPath="$(mktemp "${TMPDIR:-/tmp}/dotfiles-defaults-domain.XXXXXX")"
  if ! defaultsInScope "$hostScope" export "$domainName" "$exportedDomainPath" 2>/dev/null; then
    rm -f -- "$exportedDomainPath"
    return 1
  fi
  "$(plistBuddyCommand)" -x -c "Print :$valueKey" "$exportedDomainPath" 2>/dev/null || printStatus=$?
  rm -f -- "$exportedDomainPath"
  return "$printStatus"
}

liveDefaultsValueMatches() {
  local hostScope="$1"
  local domainName="$2"
  local valueKey="$3"
  local trackedValuePath="$4"
  local liveValue
  if ! liveValue="$(printLiveDefaultsValue "$hostScope" "$domainName" "$valueKey")"; then
    return 1
  fi
  [[ "$liveValue" == "$(<"$trackedValuePath")" ]]
}

writeTrackedDefaultsValue() {
  local hostScope="$1"
  local domainName="$2"
  local valueKey="$3"
  local trackedValuePath="$4"
  defaultsInScope "$hostScope" write "$domainName" "$valueKey" "$(<"$trackedValuePath")"
}

convergeDefaultsValue() {
  local noteLabel="$1"
  local valueType="$2"
  local writtenValue="$3"
  local expectedReadBack="$4"
  local domainName="$5"
  local valueKey="$6"
  local hostScope="${7:-any}"
  if [[ "$(defaultsInScope "$hostScope" read "$domainName" "$valueKey" 2>/dev/null)" == "$expectedReadBack" ]]; then
    notePresent "$noteLabel" "$expectedReadBack"
    return 0
  fi
  if ! defaultsInScope "$hostScope" write "$domainName" "$valueKey" "$valueType" "$writtenValue"; then
    noteWarned "$noteLabel" "defaults write failed"
    return 1
  fi
  noteApplied "$noteLabel" "set to $expectedReadBack"
}
