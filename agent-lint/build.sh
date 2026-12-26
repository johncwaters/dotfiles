#!/usr/bin/env bash

set -euo pipefail

# shellcheck source=./cargo-environment.sh
source "$(dirname -- "${BASH_SOURCE[0]}")/cargo-environment.sh"
buildsDirectory="${AGENT_LINT_BUILDS:-$HOME/.local/share/agent-lint}"
builtBinary="$buildsDirectory/$AGENT_LINT_SOURCE_HASH/agent-lint"
maxBuildAttempts=3

isBuiltFromThisSource() {
  [[ -x "$1" && "$("$1" version 2>/dev/null)" == "$AGENT_LINT_SOURCE_HASH" ]]
}

buildOnce() {
  local stagedBinary="$builtBinary.$$"
  cargo build --release --locked --quiet --manifest-path "$crateDirectory/Cargo.toml" >&2
  mkdir -p -- "$(dirname -- "$builtBinary")"
  cp -- "$CARGO_TARGET_DIR/release/agent-lint" "$stagedBinary"
  if isBuiltFromThisSource "$stagedBinary"; then
    mv -f -- "$stagedBinary" "$builtBinary"
    return 0
  fi
  rm -f -- "$stagedBinary"
}

for ((attempt = 1; attempt <= maxBuildAttempts; attempt++)); do
  isBuiltFromThisSource "$builtBinary" && break
  buildOnce
done
if isBuiltFromThisSource "$builtBinary"; then
  printf '%s\n' "$builtBinary"
  exit 0
fi
printf 'agent-lint: another checkout kept replacing the build in %s\n' "$CARGO_TARGET_DIR" >&2
exit 1
