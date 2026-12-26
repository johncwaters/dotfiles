# shellcheck shell=bash

crateDirectory="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
AGENT_LINT_SOURCE_HASH="$(bash "$crateDirectory/source-hash.sh")"
CARGO_TARGET_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/agent-lint/target"
export AGENT_LINT_SOURCE_HASH CARGO_TARGET_DIR
