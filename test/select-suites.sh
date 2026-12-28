#!/usr/bin/env bash

set -euo pipefail

repoRoot="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
crossCuttingSuites=(test/bootstrap.sh test/packages-lib.sh test/dot.sh test/repo-wiring.sh test/devbox-run-tests.sh)
mentionedNames=()
changesAnInstallerInput=0
declare -A selectedSuites=([test/repo-wiring.sh]=1)

allSuites() {
  local topicSuite
  for topicSuite in "$repoRoot"/*/test.sh; do
    [[ ! -f "$topicSuite" ]] || printf '%s\n' "${topicSuite#"$repoRoot/"}"
  done
  printf '%s\n' "${crossCuttingSuites[@]}"
}

selectEverySuite() {
  cat > /dev/null
  allSuites
  exit 0
}

aiInstallerLinksByNameWithoutReading() {
  [[ "$1" == M && "$2" != */package-lock.json ]] || return 1
  [[ "$2" == ai/skills/* || "$2" == ai/workflows/* || "$2" == ai/hud/* ]]
}

classifyChange() {
  local changeStatus="$1" changedPath="$2"
  local topic="${changedPath%%/*}"
  if [[ "$changedPath" != */* ]]; then
    [[ "$changedPath" == *.md ]] || selectEverySuite
    mentionedNames+=("$changedPath")
    return 0
  fi
  [[ -f "$repoRoot/$topic/test.sh" && "$topic" != test ]] || selectEverySuite
  if aiInstallerLinksByNameWithoutReading "$changeStatus" "$changedPath"; then
    selectedSuites[ai/test/behavior.sh]=1
    mentionedNames+=("$(cut -d/ -f1,2 <<< "$changedPath")")
    return 0
  fi
  changesAnInstallerInput=1
  selectedSuites["$topic/test.sh"]=1
  mentionedNames+=("$topic")
}

filesOfSuite() {
  local suite="$1"
  printf '%s\n' "$repoRoot/$suite"
  [[ "$suite" != test/* ]] || return 0
  find "$repoRoot/${suite%/*}" -maxdepth 1 -type f \( -name '*.sh' -o -name '*.bash' \)
  [[ "$suite" == ai/* || ! -d "$repoRoot/${suite%/*}/test" ]] || find "$repoRoot/${suite%/*}/test" -type f
}

suiteMentions() {
  local suiteFiles=()
  mapfile -t suiteFiles < <(filesOfSuite "$1")
  grep -qE -- "(^|[^A-Za-z0-9_-])${2//./\\.}($|[^A-Za-z0-9_-])" "${suiteFiles[@]}"
}

convergesMoreThanTheAiTopic() {
  [[ "$1" != ai/test.sh ]] && grep -qF 'cp -R "$repoRoot/."' "$repoRoot/$1"
}

selectBehaviorSuiteWhenItNamesTheChange() {
  local mentionedName
  for mentionedName in "${mentionedNames[@]}"; do
    ! suiteMentions ai/test/behavior.sh "$mentionedName" || selectedSuites[ai/test/behavior.sh]=1
  done
}

selectReachedSuites() {
  local suite mentionedName
  while IFS= read -r suite; do
    if ((changesAnInstallerInput == 1)) && convergesMoreThanTheAiTopic "$suite"; then
      selectedSuites["$suite"]=1
    fi
    for mentionedName in "${mentionedNames[@]}"; do
      [[ "$suite" != ai/test.sh || "$mentionedName" != ai/* ]] || continue
      ! suiteMentions "$suite" "$mentionedName" || selectedSuites["$suite"]=1
    done
  done < <(allSuites)
}

while IFS=$'\t' read -r changeStatus changedPath; do
  classifyChange "$changeStatus" "$changedPath"
done
((${#mentionedNames[@]} > 0)) || selectEverySuite
selectReachedSuites
selectBehaviorSuiteWhenItNamesTheChange
if [[ -n "${selectedSuites[ai/test.sh]:-}" ]]; then
  unset 'selectedSuites[ai/test/behavior.sh]'
fi
printf '%s\n' "${!selectedSuites[@]}" | sort
