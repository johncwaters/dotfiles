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
if [[ " $* " == *' show-environment '* && -f "$DOTFILES_TEST_STATE/manager-path" ]]; then
  managerPath="$(< "$DOTFILES_TEST_STATE/manager-path")"
  [[ "$managerPath" != *' '* ]] || managerPath="\$'$managerPath'"
  printf 'LANG=C.UTF-8\nPATH=%s\n' "$managerPath"
fi
[[ -f "$DOTFILES_TEST_STATE/pinned-service-path" && " $* " == *' show '* && " $* " == *' --user '* ]] || exit 0
printf 'Id=pipewire.service\nEnvironment=\n\nEnvironment=PATH=%s HOME=/nowhere\nId=pinned.service\n' \
  "$(< "$DOTFILES_TEST_STATE/pinned-service-path")"
if [[ -f "$DOTFILES_TEST_STATE/pinned-environment-file" ]]; then
  fromFileServicePath=/usr/local/bin
  [[ -f "$DOTFILES_TEST_STATE/from-file-service-path" ]] && fromFileServicePath="$(< "$DOTFILES_TEST_STATE/from-file-service-path")"
  printf '\nEnvironment=PATH=%s\nEnvironmentFiles=%s (ignore_errors=yes)\nId=from-file.service\n' \
    "$fromFileServicePath" "$(< "$DOTFILES_TEST_STATE/pinned-environment-file")"
fi
[[ -f "$DOTFILES_TEST_STATE/listed-units" ]] || exit 0
printf '\n'
cat "$DOTFILES_TEST_STATE/listed-units"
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

printf 'PATH="%s"\n' "$sandbox/.local/share/mise/shims" > "$sandbox/etc/environment"
printf '%s\n' "$sandbox/etc/environment" > "$stubState/pinned-environment-file"
printf '%s\n' "$pinnedServiceDirectory" > "$stubState/from-file-service-path"
linkCoreUtilities --into "$stubBin" rm
: > "$commandLog"
runInstall > /dev/null || true
withdrawCommand rm
rm -f -- "$stubState/pinned-environment-file" "$stubState/from-file-service-path" "$sandbox/etc/environment"
check "a service whose /etc/environment PATH overrides its own Environment= PATH lets NodeSource node go" \
  logHas 'remove -y nodejs'

npxDirectory="$sandbox/npx-bin"
mkdir -p "$npxDirectory"
printf '#!/usr/bin/env node\n' > "$npxDirectory/npx"
chmod +x "$npxDirectory/npx"
printf '%s:%s:%s\n' "$sandbox/My Tools" "$npxDirectory" "$pinnedServiceDirectory" > "$stubState/manager-path"
printf 'ExecStart={ path=npx ; argv[]=npx watcher ; ignore_errors=no ; status=0/0 }\nId=npx-watcher.service\n\n%s\n' \
  'ExecStart={ path=/bin/sh ; argv[]=/bin/sh -c cd /srv; node server.js ; ignore_errors=no ; status=0/0 }' > "$stubState/listed-units"
printf 'Id=shell-watcher.service\n' >> "$stubState/listed-units"
: > "$commandLog"
managerPathOutput="$(runInstall)" || true
rm -f -- "$stubState/listed-units" "$stubState/manager-path"
check "a service running npx through its manager's PATH keeps NodeSource node while that PATH's node is it" \
  logLacks 'remove -y nodejs'
check "the converge names the service that reaches NodeSource node through npx on a manager PATH systemd quotes" \
  outputMatches "$managerPathOutput" 'system node.*kept.*npx-watcher\.service'
check "the converge names the service whose shell command runs node after a semicolon" \
  outputMatches "$managerPathOutput" 'system node.*kept.*shell-watcher\.service'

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
{
  printf '# m h dom mon dow command\n*/2 * * * * PATH=%q %q %q tick >> /dev/null 2>&1\n' \
    "$sandbox/.local/share/mise/shims" "$sandbox/usr/bin/node" "$sandbox/watcher.ts"
  printf 'PATH=%s\n*/5 * * * * ~/bin/sync.js\n*/5 * * * * cd ~/app && ./tool run\n' "$pinnedServiceDirectory"
  printf '*/5 * * * * PATH=/opt/none:$PATH node job.js\n*/5 * * * * export PATH=/opt/none:$PATH; node job.js\n'
  printf '*/5 * * * * PATH=%s true; node job.js\n*/5 * * * * PATH=%s:$PATH node job.js\n' \
    "$sandbox/.local/share/mise/shims" "$sandbox/.local/share/mise/shims"
} > "$stubState/account-crontab"
mkdir -p "$sandbox/bin" "$sandbox/app"
printf '#!/usr/bin/env node\n' > "$sandbox/bin/sync.js"
printf '#!%s\n' "$sandbox/usr/bin/node" > "$sandbox/app/tool"
chmod +x "$sandbox/bin/sync.js" "$sandbox/app/tool"
{
  printf 'SHELL=/bin/sh\n0 4 * * * root node /opt/nightly.js\n'
  printf 'PATH=%s:/usr/bin\n30 4 * * * root cd /opt && node nightly.js\n' "$pinnedServiceDirectory"
  printf 'PATH=%s\n45 4 * * * root PATH=%s node late.js\n' "$sandbox/.local/share/mise/shims" "$pinnedServiceDirectory"
  printf 'NIGHTLY_NODE=%s\n50 4 * * * root "%s" later.js\n' "$sandbox/usr/bin/node" "\$NIGHTLY_NODE"
  printf '55 4 * * * root %s latest.js\n' "\${NODE:-$sandbox/usr/bin/node}"
  printf 'PATH=%s:%s\n5 5 * * * root npx tick\n' "$npxDirectory" "$pinnedServiceDirectory"
  printf '10 5 * * * root %s run\n' "$sandbox/watch-with-node"
} > "$sandbox/etc/cron.d/nightly"
printf '#!%s\n' "$sandbox/usr/bin/node" > "$sandbox/watch-with-node"
chmod +x "$sandbox/watch-with-node"
: > "$commandLog"
cronRunOutput="$(runInstall)" || true
nightlyTable="$sandbox/etc/cron\\.d/nightly"
check "a cron job running NodeSource node by its path, a variable, a PATH it sets, npx or a node script keeps it" \
  logLacks 'remove -y nodejs'
check "the converge names each cron line that still runs NodeSource node, and no line above the PATH that reaches it" \
  outputMatches "$cronRunOutput" "system node.*kept.*: crontab line 2, crontab line 4, crontab line 5, crontab line 6, crontab line 7, crontab line 8, $nightlyTable line 4, $nightlyTable line 6, $nightlyTable line 7, $nightlyTable line 8, $nightlyTable line 9, $nightlyTable line 11, $nightlyTable line 12\$"
check "a cron command reaches node through its home, the folder it changes to, and the PATH in force where it runs" \
  outputMatches "$cronRunOutput" 'system node.*kept.*: crontab line 2, crontab line 4, crontab line 5, crontab line 6, crontab line 7, crontab line 8, '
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

printf '#!/usr/bin/env node\n' > "$sandbox/locked-job"
chmod 000 "$sandbox/locked-job"
printf '0 6 * * * app %s\n' "$sandbox/locked-job" > "$sandbox/etc/cron.d/nightly"
: > "$commandLog"
lockedJobOutput="$(runInstall)" || true
rm -f -- "$sandbox/etc/cron.d/nightly" "$sandbox/locked-job"
check "a cron job whose program the converge cannot read keeps NodeSource node" logLacks 'remove -y nodejs'
check "the converge says it could not read what reaches node when a job's program is unreadable" \
  outputMatches "$lockedJobOutput" 'system node.*kept, could not read which services or cron jobs reach it'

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
writeLaunchAgent() {
  local agentPath="$2"
  {
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">\n<dict>\n'
    [[ -z "$agentPath" ]] || printf '\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>PATH</key>\n\t\t<string>%s</string>\n\t</dict>\n' "$agentPath"
    printf '\t<key>ProgramArguments</key>\n\t<array>\n'
    printf '\t\t<string>%s</string>\n' "${@:3}"
    printf '\t</array>\n</dict>\n</plist>\n'
  } > "$sandbox/Library/LaunchAgents/$1"
}
mkdir -p "$sandbox/Library/LaunchAgents"
cp "$stubState/available/node" "$darwinHomebrewPrefix/bin/node"
writeLaunchAgent pinned.agent.plist "$darwinHomebrewPrefix/bin" /usr/bin/true
writeLaunchAgent env.agent.plist "" /usr/bin/env "$darwinHomebrewPrefix/bin/node" watcher.js
writeLaunchAgent script.agent.plist "" /bin/sh -c "$(printf 'cd /tmp\n%s watcher.js' "$darwinHomebrewPrefix/bin/node")"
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
check "darwin names the LaunchAgent that runs Homebrew node as an argument of env" \
  outputMatches "$darwinStrandedOutput" 'system node.*kept.*env\.agent\.plist'
check "darwin names the LaunchAgent whose multi-line shell script runs Homebrew node" \
  outputMatches "$darwinStrandedOutput" 'system node.*kept.*script\.agent\.plist'
withdrawCommand plutil
rm -rf "$sandbox/Library/LaunchAgents"
