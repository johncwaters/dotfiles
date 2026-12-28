pinnedServiceDirectory="$sandbox/pinned-service-bin"
mkdir -p "$sandbox/usr/bin" "$sandbox/run/systemd/system" "$pinnedServiceDirectory"
cp "$stubState/available/node" "$sandbox/usr/bin/node"

writeSystemctlReportingServicePath() {
  printf '%s\n' "$1" > "$stubState/pinned-service-path"
  writeStub systemctl <<'STUB'
#!/usr/bin/env bash
printf 'systemctl %s\n' "$*" >> "$DOTFILES_TEST_LOG"
if [[ -f "$DOTFILES_TEST_STATE/user-manager-absent" && " $* " == *' --user '* ]]; then
  printf 'Failed to connect to bus: No medium found\n' >&2
  exit 1
fi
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

mkdir -p "$sandbox/etc"
printf 'PATH="%s:/usr/bin"\n' "$pinnedServiceDirectory" > "$sandbox/etc/environment"
printf '%s\n' "$sandbox/etc/environment" > "$stubState/pinned-environment-file"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
systemEnvironmentRunOutput="$(runInstall)" || true
withdrawCommand rm
rm -f -- "$stubState/pinned-environment-file" "$sandbox/etc/environment"
check "a service reading the system-wide /etc/environment PATH lets NodeSource node go" logHas 'remove -y nodejs'
check "the converge does not name a service that only reads /etc/environment" \
  outputLacks "$systemEnvironmentRunOutput" 'from-file.service'

writeSystemctlReportingServicePath "$sandbox/.local/share/mise/shims:$pinnedServiceDirectory"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
runInstall > /dev/null || true
withdrawCommand rm
check "a service whose own PATH finds mise's shims first lets NodeSource node go" logHas 'remove -y nodejs'

cronOnlyListed() {
  logHas 'crontab -l' && ! grep '^crontab ' "$commandLog" | grep -qvx 'crontab -l'
}

retiredAfterListingCrontab() {
  logHas 'crontab -l' && logHas 'remove -y nodejs'
}

writeStub crontab <<'STUB'
#!/usr/bin/env bash
printf 'crontab %s\n' "$*" >> "$DOTFILES_TEST_LOG"
if [[ -f "$DOTFILES_TEST_STATE/account-crontab-refusal" ]]; then
  cat "$DOTFILES_TEST_STATE/account-crontab-refusal" >&2
  exit 1
fi
cat "$DOTFILES_TEST_STATE/account-crontab"
STUB
provideCommand crontab
mkdir -p "$sandbox/etc/cron.d"
printf '# m h dom mon dow command\n*/2 * * * * PATH=%q %q %q tick >> /dev/null 2>&1\n' \
  "$sandbox/.local/share/mise/shims" "$sandbox/usr/bin/node" "$sandbox/watcher.ts" > "$stubState/account-crontab"
{
  printf 'SHELL=/bin/sh\n0 4 * * * root node /opt/nightly.js\n'
  printf 'PATH=%s:/usr/bin\n30 4 * * * root cd /opt && node nightly.js\n' "$pinnedServiceDirectory"
  printf 'PATH=%s\n45 4 * * * root PATH=%s node late.js\n' "$sandbox/.local/share/mise/shims" "$pinnedServiceDirectory"
  printf 'NIGHTLY_NODE=%s\n50 4 * * * root "%s" later.js\n' "$sandbox/usr/bin/node" "\$NIGHTLY_NODE"
  printf '55 4 * * * root %s latest.js\n' "\${NODE:-$sandbox/usr/bin/node}"
} > "$sandbox/etc/cron.d/nightly"
: > "$commandLog"
cronRunOutput="$(runInstall)" || true
nightlyTable="$sandbox/etc/cron\\.d/nightly"
check "a cron job running NodeSource node by its path, a variable or a PATH it sets keeps it" logLacks 'remove -y nodejs'
check "the converge names each cron line that still runs NodeSource node, and no line above the PATH that reaches it" \
  outputMatches "$cronRunOutput" "system node.*kept.*: crontab line 2, $nightlyTable line 4, $nightlyTable line 6, $nightlyTable line 7, $nightlyTable line 9\$"
check "reading cron jobs only lists the account crontab" cronOnlyListed

rm -f -- "$sandbox/etc/cron.d/nightly"
printf 'no crontab for carbon\n' > "$stubState/account-crontab-refusal"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
runInstall > /dev/null || true
withdrawCommand rm
check "an account with no crontab and no cron job reaching NodeSource node lets it go" retiredAfterListingCrontab

printf '0 4 * * * root %s /opt/nightly.js\n' "$sandbox/usr/bin/node" > "$sandbox/etc/cron.d/nightly"
chmod 300 "$sandbox/etc/cron.d"
: > "$commandLog"
unlistableCronOutput="$(runInstall)" || true
chmod 755 "$sandbox/etc/cron.d"
rm -f -- "$sandbox/etc/cron.d/nightly"
check "a cron.d folder the converge cannot list keeps NodeSource node" logLacks 'remove -y nodejs'
check "the converge says it could not read what reaches node when cron.d cannot be listed" \
  outputMatches "$unlistableCronOutput" 'system node.*kept, could not read which services or cron jobs reach it'

printf 'crontab: cannot open spool directory\n' > "$stubState/account-crontab-refusal"
: > "$commandLog"
unreadableCronOutput="$(runInstall)" || true
check "an account crontab that cannot be listed keeps NodeSource node" logLacks 'remove -y nodejs'
check "the converge says it could not read what reaches node when the crontab cannot be listed" \
  outputMatches "$unreadableCronOutput" 'system node.*kept, could not read which services or cron jobs reach it'
withdrawCommand crontab
rm -f -- "$stubState/account-crontab-refusal" "$stubState/account-crontab"

userScopeOnlyListed() {
  logHas 'systemd-analyze --user unit-paths' && ! grep '^systemd-analyze ' "$commandLog" | grep -qvx 'systemd-analyze --user unit-paths'
}

writeStub systemd-analyze <<'STUB'
#!/usr/bin/env bash
printf 'systemd-analyze %s\n' "$*" >> "$DOTFILES_TEST_LOG"
cat "$DOTFILES_TEST_STATE/user-unit-paths"
STUB
provideCommand systemd-analyze
userUnitDirectory="$sandbox/.config/systemd/user"
mkdir -p "$userUnitDirectory/timers.target.wants"
printf '%s\n' "$userUnitDirectory" "$sandbox/.local/share/systemd/user" /usr/lib/systemd/user > "$stubState/user-unit-paths"
: > "$stubState/user-manager-absent"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
noUserManagerOutput="$(runInstall)" || true
withdrawCommand rm
check "an account with no user manager and no user unit of its own lets NodeSource node go" logHas 'remove -y nodejs'
check "an account with no user manager no longer warns that it could not read what reaches node" \
  outputLacks "$noUserManagerOutput" 'could not read'
check "the user scope is read only through systemd-analyze's unit paths" userScopeOnlyListed

: > "$userUnitDirectory/watcher.service"
: > "$commandLog"
userUnitOutput="$(runInstall)" || true
rm -f -- "$userUnitDirectory/watcher.service"
check "an account user unit while no user manager runs keeps NodeSource node" logLacks 'remove -y nodejs'
check "the converge says it could not read what reaches node while an account user unit exists" \
  outputMatches "$userUnitOutput" 'system node.*kept, could not read which services or cron jobs reach it'

for heldFile in pipewire.service.d/10-path.conf service.d/10-path.conf default.target.wants/app.service \
  ../../autostart/watcher.desktop; do
  mkdir -p "$userUnitDirectory/${heldFile%/*}"
  : > "$userUnitDirectory/$heldFile"
  : > "$commandLog"
  runInstall > /dev/null || true
  rm -rf -- "${userUnitDirectory:?}/${heldFile%/*}"
  check "an account's $heldFile under its user unit folder keeps NodeSource node while no user manager runs" \
    logLacks 'remove -y nodejs'
done

mkdir -p "$sandbox/run/user/$(id -u)"
: > "$commandLog"
runtimeDirectoryOutput="$(runInstall)" || true
rmdir "$sandbox/run/user/$(id -u)" "$sandbox/run/user"
check "a user runtime directory the manager cannot answer for keeps NodeSource node" logLacks 'remove -y nodejs'
check "the converge says it could not read what reaches node while a user runtime directory exists" \
  outputMatches "$runtimeDirectoryOutput" 'system node.*kept, could not read which services or cron jobs reach it'
withdrawCommand systemd-analyze
rm -f -- "$stubState/user-manager-absent" "$stubState/user-unit-paths"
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
  DOTFILES_ETC_PATH="$sandbox/etc" \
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
