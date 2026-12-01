#!/usr/bin/env bash

set -uo pipefail

selfDirectory="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repoRoot="$(cd -- "$selfDirectory/.." && pwd)"
failedSuites=()

runSuite() {
  local suiteName="$1"
  shift
  printf '\n=== %s ===\n' "$suiteName"
  if "$@"; then
    return 0
  fi
  failedSuites+=("$suiteName")
}

suiteLabel() {
  case "$1" in
    test/*) basename -- "$1" .sh ;;
    */test.sh) dirname -- "$1" ;;
    *) printf '%s\n' "${1%.sh}" ;;
  esac
}

changedEntriesOrNoneForEverySuite() {
  [[ "${1:-}" == --changed ]] || return 0
  local mergeBase
  mergeBase="$(git -C "$repoRoot" merge-base HEAD origin/main 2>/dev/null)" || return 0
  git -C "$repoRoot" -c core.quotePath=false diff --name-status --no-renames "$mergeBase" || return 1
  git -C "$repoRoot" -c core.quotePath=false ls-files --others --exclude-standard | sed $'s/^/A\t/'
}

if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --changed ) ]]; then
  printf 'usage: run-all.sh [--changed]\n' >&2
  exit 2
fi

selectedSuites="$(changedEntriesOrNoneForEverySuite "$@" | bash "$selfDirectory/select-suites.sh")" || exit 1
while IFS= read -r suite <&3; do
  runSuite "$(suiteLabel "$suite")" bash "$repoRoot/$suite"
done 3<<< "$selectedSuites"

if ((${#failedSuites[@]} > 0)); then
  printf '\nfailing suites: %s\n' "${failedSuites[*]}"
  exit 1
fi
printf '\n%s of %s suites passed\n' "$(wc -l <<< "$selectedSuites" | tr -d ' ')" "$(bash "$selfDirectory/select-suites.sh" < /dev/null | wc -l | tr -d ' ')"
