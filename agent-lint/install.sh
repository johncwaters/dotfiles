#!/usr/bin/env bash

if [[ -z "${dotfilesRepo:-}" ]]; then
  # shellcheck source=../script/lib/context.sh
  source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../script/lib" && pwd)/context.sh"
  requireAliasResolvesToRepo
fi
# shellcheck source=../script/lib/packages.sh
source "$dotfilesRepo/script/lib/packages.sh"

installedLink="$HOME/.local/bin/agent-lint"
unusedBuildDays=30

removeUnusedBuilds() {
  local currentBuildDirectory="$1"
  find "$(dirname -- "$currentBuildDirectory")" -mindepth 1 -maxdepth 1 -type d -mtime "+$unusedBuildDays" \
    ! -path "$currentBuildDirectory" -exec rm -rf -- {} +
}

installAgentLint() {
  local builtBinary
  local failedSamples
  refreshSessionPath
  if ! command -v cargo > /dev/null 2>&1; then
    noteWarned "agent-lint" "not built: this machine has no cargo, so no agent here is held to the coding rules"
    return 0
  fi
  if ! builtBinary="$(bash "$dotfilesRepo/agent-lint/build.sh")"; then
    noteWarned "agent-lint" "cargo build failed; the build installed before stays in place"
    return 0
  fi
  if ! failedSamples="$("$builtBinary" self-test)"; then
    noteWarned "agent-lint" "self-test failed, so this build is not installed: $failedSamples"
    return 0
  fi
  printf '%s\n' "$dotfilesAlias/agent-lint" > "$(dirname -- "$builtBinary")/source"
  repointLink "agent-lint" "$builtBinary" "$installedLink"
  removeUnusedBuilds "$(dirname -- "$builtBinary")"
}

installAgentLint
finishTopic
