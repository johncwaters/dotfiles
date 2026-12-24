#!/usr/bin/env bash

if [[ -z "${dotfilesRepo:-}" ]]; then
  source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../script/lib" && pwd)/context.sh"
  requireAliasResolvesToRepo
fi
source "$dotfilesRepo/script/lib/packages.sh"

miseConfDirectory="$HOME/.config/mise/conf.d"
selfUpdatingMisePath="$HOME/.local/bin/mise"

ensureMise() {
  refreshSessionPath
  if command -v mise >/dev/null 2>&1; then
    notePresent "mise" "already installed"
    return 0
  fi
  noteStarting "mise" "running official installer"
  local installerLog
  installerLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-mise-install.XXXXXX")"
  if ! installFromVendorScript "mise" sh https://mise.run "$installerLog"; then
    rm -f -- "$installerLog"
    return 1
  fi
  rm -f -- "$installerLog"
  refreshSessionPath
  if ! command -v mise >/dev/null 2>&1; then
    noteWarned "mise" "installed, but not on PATH yet"
    return 1
  fi
  noteInstalled "mise" "installed"
}

linkMiseConfig() {
  linkEntry "mise config" "mise/config.toml" "$miseConfDirectory/dotfiles.toml"
  convergeProfileLink "mise profile config" "mise.toml" "$miseConfDirectory/profile.toml"
}

installMiseTools() {
  local missingTools
  local installLog
  if ! missingTools="$(mise ls --missing 2>/dev/null)"; then
    noteWarned "mise tools" "could not list missing tools"
    return 0
  fi
  if [[ -z "$missingTools" ]]; then
    notePresent "mise tools" "installed"
    return 0
  fi
  noteStarting "mise tools" "installing"
  installLog="$(mktemp "${TMPDIR:-/tmp}/dotfiles-mise-tools.XXXXXX")"
  if ! MISE_YES=1 mise install >"$installLog" 2>&1; then
    noteWarned "mise tools" "install failed: $(lastLogLine "$installLog")"
    rm -f -- "$installLog"
    return 0
  fi
  rm -f -- "$installLog"
  noteInstalled "mise tools" "installed"
}

upgradeSelfUpdatingMise() {
  [[ "$(command -v mise)" == "$selfUpdatingMisePath" ]] || return 0
  if ! mise self-update --yes >/dev/null 2>&1; then
    recordFailedUpgrade mise-self-update mise unknown unknown
  fi
}

upgradeMiseTools() {
  [[ -n "${DOTFILES_UPGRADE:-}" ]] || return 0
  upgradeSelfUpdatingMise
  local outdatedTools
  if ! outdatedTools="$(mise outdated --json 2>/dev/null)"; then
    recordFailedUpgrade mise tools unknown unknown
    return 0
  fi
  [[ "$outdatedTools" != "{}" ]] || return 0
  if ! MISE_YES=1 mise upgrade >/dev/null 2>&1; then
    recordFailedUpgrade mise tools unknown unknown
    return 0
  fi
  noteInstalled "mise tools" "upgraded"
}

pruneMiseTools() {
  local prunableTools
  prunableTools="$(mise ls --prunable 2>/dev/null)" || return 0
  [[ -n "$prunableTools" ]] || return 0
  if ! MISE_YES=1 mise prune >/dev/null 2>&1; then
    noteWarned "mise tools" "prune failed"
    return 0
  fi
  noteApplied "mise tools" "unused versions removed"
}

cd -- "$HOME" || exit 1
if ensureMise; then
  linkMiseConfig
  installMiseTools
  upgradeMiseTools
  pruneMiseTools
fi

finishTopic
