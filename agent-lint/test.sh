#!/usr/bin/env bash

set -euo pipefail

topicDir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repoRoot="$(cd -- "$topicDir/.." && pwd)"
# shellcheck source=../test/harness.sh
source "$repoRoot/test/harness.sh"
# shellcheck source=./cargo-environment.sh
source "$topicDir/cargo-environment.sh"

builtBinary="$(bash "$topicDir/build.sh")"
export AGENT_LINT_BINARY="$builtBinary"

check "the code is formatted" cargo fmt --manifest-path "$topicDir/Cargo.toml" --check
check "Clippy passes with warnings refused" \
  cargo clippy --release --locked --quiet --all-targets --manifest-path "$topicDir/Cargo.toml" -- --deny warnings
check "every rule refuses and passes its own samples, through the linters too" "$builtBinary" self-test --linters
check "each agent starts the program before and after exactly the edits it can read" \
  node --input-type=module - "$repoRoot" "$builtBinary" <<'JS'
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
const [repoRoot, builtBinary] = process.argv.slice(2);
const toolsByAgent = JSON.parse(execFileSync(builtBinary, ["tools", "--json"], { encoding: "utf8" }));
const wiringFileByAgent = { claude: "settings", codex: "codex-hooks", agy: "agy-hooks" };
assert.deepEqual(Object.keys(toolsByAgent).sort(), Object.keys(wiringFileByAgent).sort());
for (const [agent, wiringFile] of Object.entries(wiringFileByAgent)) {
  const entries = Object.values(JSON.parse(fs.readFileSync(`${repoRoot}/ai/${wiringFile}.base.json`, "utf8")).hooks).flat();
  const wiredEntries = entries.filter((entry) => JSON.stringify(entry).includes("bin/agent-lint"));
  const started = wiredEntries.flatMap(({ hooks }) => hooks).map(({ command }) => command.match(/bin\/agent-lint"? (hook .+)$/)?.[1]).filter(Boolean);
  assert.deepEqual(started, [`hook pre-edit --agent=${agent}`, `hook post-edit --agent=${agent}`]);
  const matchers = wiredEntries.map(({ matcher }) => matcher);
  for (const matcher of matchers) assert.deepEqual(matcher.replace(/[$^()]/g, "").split("|").sort(), toolsByAgent[agent].sort());
}
JS
startSandboxHome "agent-lint"
sandboxPath="$(cd -- "$sandbox" && pwd -P)"
XDG_STATE_HOME="$sandboxPath/.local/state"
export XDG_STATE_HOME
check "the hook and commit tests pass" cargo test --release --locked --quiet --manifest-path "$topicDir/Cargo.toml"

installedLink="$sandbox/.local/bin/agent-lint"
sandboxBinary="$sandbox/.local/share/agent-lint/$AGENT_LINT_SOURCE_HASH/agent-lint"
mkdir -p "$(dirname -- "$sandboxBinary")"
cp -- "$builtBinary" "$sandboxBinary"

firstInstall="$(runTopicInstall "$topicDir")"
check "an install links the binary built from this source" test "$(readlink -- "$installedLink")" = "$sandboxBinary"
check "doctor finds the installed build current" env HOME="$sandbox" "$installedLink" doctor
checkRerunIsQuiet "a second install changes nothing" "$(runTopicInstall "$topicDir")"
check "the first install reports its link" outputHas "$firstInstall" "agent-lint"

staleBuildDirectory="$sandbox/stale-build"
mkdir -p "$staleBuildDirectory" "$sandbox/other-source/src" "$sandbox/other-source/tools"
cp -- "$builtBinary" "$staleBuildDirectory/agent-lint"
cp -- "$topicDir/source-hash.sh" "$topicDir/Cargo.toml" "$topicDir/Cargo.lock" "$sandbox/other-source/"
printf 'fn main() {}\n' > "$sandbox/other-source/src/main.rs"
printf '%s\n' "$sandbox/other-source" > "$staleBuildDirectory/source"
doctorNamesTheStaleBuild() {
  local doctorOutput
  ! doctorOutput="$("$staleBuildDirectory/agent-lint" doctor)" && outputHas "$doctorOutput" "other-source/install.sh"
}
check "doctor names a build older than its source" doctorNamesTheStaleBuild

cargolessBin="$sandbox/cargoless-bin"
mkdir -p "$cargolessBin" "$sandbox/cargoless-home"
linkCoreUtilities --into "$cargolessBin" bash dirname cat grep sed find git readlink mkdir uname id head
ln -s "$repoRoot" "$sandbox/cargoless-home/.dotfiles"
cargolessStatus=0
cargolessInstall="$(env -i HOME="$sandbox/cargoless-home" PATH="$cargolessBin" XDG_STATE_HOME="$XDG_STATE_HOME" DOTFILES_PLATFORM="$DOTFILES_PLATFORM" DOTFILES_PROFILE=cloud NO_COLOR=1 bash "$topicDir/install.sh")" || cargolessStatus=$?
check "a machine without cargo is told so" outputHas "$cargolessInstall" "this machine has no cargo"
check "a machine without cargo gets a warning and no link" test "$cargolessStatus" -eq 1 -a ! -e "$sandbox/cargoless-home/.local/bin/agent-lint"

reportTopicResults "agent-lint"
