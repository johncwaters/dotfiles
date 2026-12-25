pinnedServiceDirectory="$sandbox/pinned-service-bin"
mkdir -p "$sandbox/usr/bin" "$sandbox/run/systemd/system" "$pinnedServiceDirectory"
cp "$stubState/available/node" "$sandbox/usr/bin/node"

writeSystemctlReportingServicePath() {
  printf '%s\n' "$1" > "$stubState/pinned-service-path"
  writeStub systemctl <<'STUB'
#!/usr/bin/env bash
printf 'systemctl %s\n' "$*" >> "$DOTFILES_TEST_LOG"
[[ -f "$DOTFILES_TEST_STATE/pinned-service-path" && " $* " == *' show '* && " $* " == *' --user '* ]] || exit 0
printf 'Id=pipewire.service\nEnvironment=\n\nEnvironment=PATH=%s HOME=/nowhere\nId=pinned.service\n' \
  "$(< "$DOTFILES_TEST_STATE/pinned-service-path")"
[[ -f "$DOTFILES_TEST_STATE/pinned-environment-file" ]] || exit 0
printf '\nEnvironment=PATH=/usr/local/bin\nEnvironmentFiles=%s (ignore_errors=yes)\nId=from-file.service\n' \
  "$(< "$DOTFILES_TEST_STATE/pinned-environment-file")"
STUB
  provideCommand systemctl
}

provideCommand dpkg-query
shellPathPrefix="$sandbox/.local/share/mise/shims:"
ln -sfn "$sandbox/usr/bin/node" "$pinnedServiceDirectory/node"
writeSystemctlReportingServicePath "$pinnedServiceDirectory:$sandbox/.local/share/mise/shims"
: > "$commandLog"
strandedRunOutput="$(runInstall)" || true
check "a service whose own PATH reaches NodeSource node first keeps it" logLacks 'remove -y nodejs'
check "the converge names the service that still needs NodeSource node" \
  outputMatches "$strandedRunOutput" 'system node.*kept.*pinned\.service'
check "reading service PATHs leaves systemd unchanged" systemctlOnlyRead

printf 'TOKEN=kept-out\nPATH="%s:/usr/bin"\n' "$pinnedServiceDirectory" > "$sandbox/pinned.env"
printf '%s\n' "$sandbox/pinned.env" > "$stubState/pinned-environment-file"
writeSystemctlReportingServicePath "$sandbox/.local/share/mise/shims:$pinnedServiceDirectory"
: > "$commandLog"
environmentFileRunOutput="$(runInstall)" || true
rm -f -- "$stubState/pinned-environment-file"
check "a service whose EnvironmentFile PATH reaches NodeSource node first keeps it" \
  outputMatches "$environmentFileRunOutput" 'system node.*kept.*from-file\.service'

writeSystemctlReportingServicePath "$sandbox/.local/share/mise/shims:$pinnedServiceDirectory"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
runInstall > /dev/null || true
withdrawCommand rm
check "a service whose own PATH finds mise's shims first lets NodeSource node go" logHas 'remove -y nodejs'
shellPathPrefix=""
withdrawCommand dpkg-query
rm -f -- "$stubState/pinned-service-path"

writeStub plutil <<'STUB'
#!/usr/bin/env bash
printf 'plutil %s\n' "$*" >> "$DOTFILES_TEST_LOG"
cat "${*: -1}"
STUB
provideCommand plutil
mkdir -p "$sandbox/Library/LaunchAgents"
cp "$stubState/available/node" "$darwinHomebrewPrefix/bin/node"
printf '%s/bin\n' "$darwinHomebrewPrefix" > "$sandbox/Library/LaunchAgents/pinned.agent.plist"
: > "$stubState/formula-installed/node"
: > "$commandLog"
darwinStrandedOutput="$(runInStubbedSandbox "$sandbox" TMPDIR="$sandboxTemp" DOTFILES_PLATFORM=darwin \
  PATH="$sandbox/.local/share/mise/shims:$stubBin:$coreBin" \
  DOTFILES_PROFILE=work DOTFILES_TEST_HOMEBREW_PREFIX="$darwinHomebrewPrefix" \
  DOTFILES_TEST_APPLICATIONS_DIRECTORY="$darwinApplicationsDirectory" \
  DOTFILES_TEST_BASH_COMPLETION_PATH="$stubBin/bash_completion" NO_COLOR=1 \
  bash "$topicDir/install.sh")" || true
check "darwin keeps Homebrew node while a LaunchAgent's own PATH reaches it first" logLacks 'brew uninstall node'
check "darwin names the LaunchAgent that still needs Homebrew node" \
  outputMatches "$darwinStrandedOutput" 'system node.*kept.*pinned\.agent\.plist'
withdrawCommand plutil
rm -rf "$sandbox/Library/LaunchAgents"
