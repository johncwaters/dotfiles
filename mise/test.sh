#!/usr/bin/env bash

set -euo pipefail

topicDir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repoRoot="$(cd -- "$topicDir/.." && pwd)"
export DOTFILES_PLATFORM=linux
source "$repoRoot/test/harness.sh"

startStubbedSandbox "mise"

sandboxTemp="$sandbox/tmp"
mkdir -p "$sandboxTemp"

coreUtilities=(
  bash sh env cat sed awk grep tail head cut tr find sort wc mktemp rm mkdir cp mv ln
  readlink basename dirname chmod cmp id stat touch true false printf test
)
linkCoreUtilities "${coreUtilities[@]}"

writeStub curl <<'STUB'
#!/usr/bin/env bash
printf 'curl %s\n' "$*" >> "$DOTFILES_TEST_LOG"
outputPath=""
requestedUrl=""
while (($# > 0)); do
  if [[ "$1" == "-o" ]]; then
    outputPath="$2"
    shift 2
    continue
  fi
  [[ "$1" == http* ]] && requestedUrl="$1"
  shift
done
[[ "$requestedUrl" == https://mise.run ]] || exit 1
[[ -n "$outputPath" ]] || exit 1
printf 'mkdir -p "$HOME/.local/bin"\ncp "$DOTFILES_TEST_STATE/available/mise" "$HOME/.local/bin/mise"\n' > "$outputPath"
STUB

writeStub mise <<'STUB'
#!/usr/bin/env bash
printf 'mise %s MISE_YES=%s cwd=%s\n' "$*" "${MISE_YES:-}" "$PWD" >> "$DOTFILES_TEST_LOG"
installedMarker="$DOTFILES_TEST_STATE/mise-tools-installed"
case "$1 ${2:-}" in
  "ls --missing")
    [[ -f "$installedMarker" ]] || printf 'node  24.24.0 (missing)\n'
    ;;
  "ls --prunable")
    [[ -f "$DOTFILES_TEST_STATE/mise-prunable" ]] && printf 'node  22.24.0\n'
    ;;
  "install "*)
    [[ ! -f "$DOTFILES_TEST_STATE/mise-install-fails" ]] || { printf 'download failed\n'; exit 1; }
    touch "$installedMarker"
    ;;
  "outdated --json")
    if [[ -f "$DOTFILES_TEST_STATE/mise-outdated" ]]; then
      printf '{"node":{"current":"24.1.0","latest":"24.24.0"}}\n'
      exit 0
    fi
    printf '{}\n'
    ;;
  "upgrade "*)
    [[ ! -f "$DOTFILES_TEST_STATE/mise-upgrade-fails" ]] || exit 1
    rm -f "$DOTFILES_TEST_STATE/mise-outdated"
    ;;
  "prune "*)
    rm -f "$DOTFILES_TEST_STATE/mise-prunable"
    ;;
esac
exit 0
STUB
provideCommand curl

runInstall() {
  cd -- "$foreignProject"
  runInStubbedSandbox "$sandbox" TMPDIR="$sandboxTemp" DOTFILES_PROFILE="${1:-personal}" NO_COLOR=1 \
    "${@:2}" bash "$topicDir/install.sh"
}

foreignProject="$sandbox/foreign-project"
mkdir -p "$foreignProject"
printf '[tools]\njq = "1.7"\n' > "$foreignProject/mise.toml"

printf '\nmise topic\n'

installStatus=0
firstRunOutput="$(runInstall personal)" || installStatus=$?
check "install exits clean" test "$installStatus" -eq 0
check "mise comes from the official installer, downloaded to a file" logHas "curl -fsSL https://mise.run -o"
check "the installer runs without sudo" logLacks "sudo "
check "mise lands in ~/.local/bin" test -x "$sandbox/.local/bin/mise"
check "the shared tools link into the global conf.d" \
  test "$(readlink "$sandbox/.config/mise/conf.d/dotfiles.toml")" = "$sandbox/.dotfiles/mise/config.toml"
check "the machine-owned global config is left to mise use -g" test ! -e "$sandbox/.config/mise/config.toml"
check "the missing tools are installed" logHas "mise install MISE_YES=1"
check "mise runs from home, so a project dot was started in is neither trusted nor installed" \
  bash -c '! grep "^mise " "$1" | grep -qv "cwd=$2\$"' _ "$commandLog" "$sandbox"
check "a converge outside the nightly run does not upgrade" logLacks "mise upgrade"
check "the first run reports what it did" outputHas "$firstRunOutput" "mise tools"

: > "$commandLog"
secondRunOutput="$(runInstall personal)"
check "a rerun reports no changes" reportsNoChanges "$secondRunOutput"
check "a rerun downloads no installer" logLacks "curl"
check "a rerun installs nothing" logLacks "mise install"

touch "$stubState/mise-prunable"
: > "$commandLog"
runInstall personal >/dev/null
check "versions no config selects are pruned" logHas "mise prune MISE_YES=1"

touch "$stubState/mise-outdated"
: > "$commandLog"
upgradeOutput="$(runInstall personal DOTFILES_UPGRADE=1)"
check "the nightly run updates mise itself" logHas "mise self-update"
check "the nightly run upgrades outdated tools" logHas "mise upgrade MISE_YES=1"
check "the nightly run reports the upgrade" outputHas "$upgradeOutput" "upgraded"

touch "$stubState/mise-outdated" "$stubState/mise-upgrade-fails"
upgradeFailureStatus=0
runInstall personal DOTFILES_UPGRADE=1 >/dev/null || upgradeFailureStatus=$?
check "a failed upgrade fails the topic" test "$upgradeFailureStatus" -ne 0
check "a failed upgrade is recorded for dot status" \
  grep -q "mise tools" "$sandbox/.local/state/dotfiles/upgrades-failed-mise-pending"
rm -f "$stubState/mise-outdated" "$stubState/mise-upgrade-fails"

rm -f "$stubState/mise-tools-installed"
touch "$stubState/mise-install-fails"
failedInstallStatus=0
failedInstallOutput="$(runInstall personal)" || failedInstallStatus=$?
check "a failed tool install warns" outputMatches "$failedInstallOutput" '\[warn\].*mise tools'
check "the warning names the last install line" outputHas "$failedInstallOutput" "download failed"
check "a warning makes the topic exit non-zero" test "$failedInstallStatus" -eq 1
rm -f "$stubState/mise-install-fails"

reportTopicResults "mise"
