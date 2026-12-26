#!/usr/bin/env bash

set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
sourcePaths="$(find "$PWD/Cargo.toml" "$PWD/Cargo.lock" "$PWD/src" "$PWD/tools" -type f | LC_ALL=C sort)"
fileHashes="$(git hash-object --no-filters --stdin-paths <<< "$sourcePaths")"
paste <(printf '%s\n' "${sourcePaths//"$PWD/"/}") <(printf '%s\n' "$fileHashes") | git hash-object --stdin
