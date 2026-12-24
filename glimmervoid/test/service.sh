# shellcheck shell=bash
: > "$commandLog"
makeGlimmervoidApp "$serverHome"
rm -rf "$serverHome/Projects/glimmervoid/.git"
printf 'gitdir: %s\n' "$toolingHome/server-app-gitdir" > "$serverHome/Projects/glimmervoid/.git"
mkdir -p "$serverHome/.claude"
printf '{}\n' > "$serverHome/.claude/.credentials.json"
serverStatus=0
serverOutput="$(runInstall "$serverHome" server)" || serverStatus=$?

check "a server home seeds from the server overlay" \
  outputMatches "$serverOutput" '\[warn\].*seeding from profiles/server/glimmervoid.overlay.json'
check "the server overlay contains only the profile differences" \
  "$realNodePath" -e 'const overlay = require(process.argv[1]); const keys = Object.keys(overlay).sort().join(","); if (keys !== "debugMode,remote") process.exit(1)' \
  "$repoRoot/profiles/server/glimmervoid.overlay.json"
check "the server seed carries a remote block without the retired enabled key" \
  test "$(configValue "$serverHome" 'Object.keys(require(process.argv[1]).remote).sort().join(",")')" = "allowedOrigins,port,publicHost"
check "the detected tailnet name replaces CHANGEME" \
  test "$(configValue "$serverHome" 'require(process.argv[1]).remote.publicHost')" = "testbox.tailnet-name.ts.net"
check "the allowed origin follows the tailnet name" \
  test "$(configValue "$serverHome" 'require(process.argv[1]).remote.allowedOrigins[0]')" = "https://testbox.tailnet-name.ts.net"
check "no CHANGEME survives on a server" \
  bash -c '! grep -q "CHANGEME" "$1/.glimmervoid/config.json"' _ "$serverHome"

check "the user unit is installed" test -f "$serverUnitPath"
check "the unit runs the release binary" grep -qx 'ExecStart=%h/.glimmervoid/bin/glimmervoid' "$serverUnitPath"
check "the unit builds nothing before starting" bash -c '! grep -q "^ExecStartPre=" "$1"' _ "$serverUnitPath"
check "the unit works out of the home, not a checkout" grep -qx 'WorkingDirectory=%h' "$serverUnitPath"
check "an OOM-killed session leaves the dashboard and its other sessions running" \
  grep -q "^OOMPolicy=continue\$" "$serverUnitPath"
serverSlicePath="$serverHome/.config/systemd/user/app-glimmervoid.slice"
check "the unit runs in the glimmervoid slice" grep -qx 'Slice=app-glimmervoid.slice' "$serverUnitPath"
check "the unit caps no memory on itself, so glimmervoid turns session scopes on" \
  bash -c '! grep -qE "^Memory(High|Max)=" "$1"' _ "$serverUnitPath"
check "the slice is installed beside the unit as the repo copy" cmp -s "$serverSlicePath" "$repoRoot/glimmervoid/app-glimmervoid.slice"
check "the slice caps its memory below the whole machine" \
  bash -c 'max="$(sed -n "s/^MemoryMax=\([0-9]\{1,\}\)%\$/\1/p" "$1")"; [[ -n "$max" ]] && (( 10#$max > 0 && 10#$max < 100 ))' _ "$serverSlicePath"
check "the slice throttles memory strictly below its hard cap" \
  bash -c 'max="$(sed -n "s/^MemoryMax=\([0-9]\{1,\}\)%\$/\1/p" "$1")"; high="$(sed -n "s/^MemoryHigh=\([0-9]\{1,\}\)%\$/\1/p" "$1")"; [[ -n "$max" && -n "$high" ]] && (( 10#$high > 0 && 10#$high < 10#$max ))' _ "$serverSlicePath"
check "the unit carries a rendered PATH" grep -q "^Environment=PATH=.\+\$" "$serverUnitPath"
check "no placeholder survives the render" \
  bash -c '! grep -qE "__(NODE|NPM|APP_DIR|HOME|PATH)__" "$1"' _ "$serverUnitPath"

check "the unit is enabled and started" logHas "systemctl --user enable --now glimmervoid"
check "the manager reloads only for a new unit" logHas "systemctl --user daemon-reload"
check "linger is turned on without a password prompt" \
  logHas "loginctl --no-ask-password enable-linger sandboxaccount"
check "the local listener is probed" logHas "http://127.0.0.1:3000/"
check "the remote listener is probed" logHas "http://127.0.0.1:3001/"
check "the health probe announces its wait before polling" \
  outputMatches "$serverOutput" '\[ \.\. \].*glimmervoid health.*waiting for HTTP 200'
check "the tailnet proxy targets the remote port" logHas "tailscale serve --bg 3001"
check "the tailnet proxy never targets the local port" logLacks "serve --bg 3000"
check "the public name is probed over TLS" logHas "https://testbox.tailnet-name.ts.net/"
check "the pairing checklist is a note, not a warning" \
  outputMatches "$serverOutput" '\[ -- \].*glimmervoid pair once per device'
check "a checklist item keeps the topic non-zero" test "$serverStatus" -eq 1
check "the dashboard clone is never cloned here" logLacks "git clone"
check "the dashboard is never built here" logLacks "npm "
check "no pairing url is minted" logLacks "glimmervoid pair"

unitFingerprintAfterFirstRun="$(cksum < "$serverUnitPath")"
localhostBackendState="$stubState/$(basename -- "$serverHome")/serve-localhost-backend"
touch "$localhostBackendState"
: > "$commandLog"
serverRerunOutput="$(runInstall "$serverHome" server)"
check "a second server run reports no change" reportsNoChanges "$serverRerunOutput"
check "the unit is unchanged on a second run" \
  test "$unitFingerprintAfterFirstRun" = "$(cksum < "$serverUnitPath")"
check "a second run enables nothing" logLacks "enable --now"
check "a second run reloads nothing" logLacks "daemon-reload"
check "a second run restarts nothing" logLacks "restart glimmervoid"
check "a second run re-serves nothing" logLacks "serve --bg"
check "a localhost route is recognized as the current remote port" logLacks "serve --bg 3001"
check "a second run keeps linger alone" logLacks "enable-linger"

printf '[Slice]\nMemoryMax=90%%\n' > "$serverSlicePath"
: > "$commandLog"
sliceEditOutput="$(runInstall "$serverHome" server)"
check "a drifted slice is rendered back" cmp -s "$serverSlicePath" "$repoRoot/glimmervoid/app-glimmervoid.slice"
check "a drifted slice is reported" outputMatches "$sliceEditOutput" '\[ ok \].*glimmervoid slice.*copied'
check "a drifted slice reloads the manager" logHas "systemctl --user daemon-reload"
check "a slice-only change restarts none of the sessions the slice holds" logLacks "restart glimmervoid"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a settled slice reloads nothing" logLacks "daemon-reload"

rm -f "$stubState/$(basename -- "$serverHome")/linger-enabled"
: > "$commandLog"
runInStubbedSandbox "$serverHome" \
  PATH="$stubBin:$coreBin" \
  TMPDIR="$sandboxTemp" \
  USER=root \
  DOTFILES_PROFILE=server \
  DOTFILES_MARKER_PATH="$serverHome/.machine-profile" \
  DOTFILES_TEST_MACHINE="$(basename -- "$serverHome")" \
  DOTFILES_TEST_REAL_NODE="$realNodePath" \
  NO_COLOR=1 \
  bash "$topicDir/install.sh" < /dev/null > /dev/null || true
check "the account handed to loginctl comes from id, not USER" \
  logHas "loginctl --no-ask-password enable-linger sandboxaccount"
check "the account USER named never reaches loginctl" logLacks "enable-linger root"
rm -f "$localhostBackendState"

extraPathDirectory="$toolingHome/extra-bin"
mkdir -p "$extraPathDirectory"
: > "$commandLog"
differentPathOutput="$(runInstall "$serverHome" server "$extraPathDirectory")"
check "a run from a different PATH renders the same unit" \
  test "$unitFingerprintAfterFirstRun" = "$(cksum < "$serverUnitPath")"
check "a run from a different PATH reports no change" reportsNoChanges "$differentPathOutput"
check "a run from a different PATH restarts nothing" logLacks "restart glimmervoid"
check "the unit PATH holds nothing the ambient PATH added" \
  bash -c '! grep -qF "extra-bin" "$1"' _ "$serverUnitPath"
check "the unit PATH ends at the system directories" \
  grep -q '^Environment=PATH=.*:/usr/local/bin:/usr/bin:/bin$' "$serverUnitPath"
check "the unit PATH carries the npm global bin unconditionally" \
  grep -qF "$serverHome/.npm-global/bin" "$serverUnitPath"
check "the unit PATH carries the glimmervoid binary directory, so spawned sessions keep the CLI" \
  grep -qF "$serverHome/.glimmervoid/bin" "$serverUnitPath"
check "the unit PATH carries the account bin unconditionally" \
  grep -qF "$serverHome/.local/bin" "$serverUnitPath"
check "the account bins outrank a node that lives in a system directory" \
  bash -c 'HOME=/home/operator; source "$1"; [[ "$(glimmervoidUnitSearchPath /usr/bin)" == "/home/operator/.glimmervoid/bin:/home/operator/.local/share/mise/shims:/home/operator/.npm-global/bin:/home/operator/.local/bin:/usr/bin:/usr/local/bin:/bin" ]]' \
  _ "$topicDir/service.sh"
check "the unit PATH never chases wherever claude happens to live" \
  bash -c '! grep -qF "$1/stub-bin" "$2"' _ "$toolingHome" "$serverUnitPath"

"$realNodePath" -e '
const fs = require("fs");
const configPath = process.argv[1];
const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
config.editorCommand = "an edit only the config file records";
fs.writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
' "$serverHome/.glimmervoid/config.json"
: > "$commandLog"
editedConfigOutput="$(runInstall "$serverHome" server)"
check "a config edited by hand restarts nothing" logLacks "restart glimmervoid"
check "a config edited by hand leaves the unit file alone" \
  test "$unitFingerprintAfterFirstRun" = "$(cksum < "$serverUnitPath")"
check "a config edited by hand reports no change" reportsNoChanges "$editedConfigOutput"

"$realNodePath" -e '
const fs = require("fs");
const configPath = process.argv[1];
const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
config.port = 3010;
fs.writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
' "$serverHome/.glimmervoid/config.json"
: > "$commandLog"
bootOnlyEditOutput="$(runInstall "$serverHome" server)"
check "a hand edited boot only key restarts the service" logHas "systemctl --user restart glimmervoid"
check "the boot only restart is reported" \
  outputMatches "$bootOnlyEditOutput" '\[ ok \].*glimmervoid service.*restarted'
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a settled boot only key restarts nothing" logLacks "restart glimmervoid"

printf 'GLIMMERVOID_TELEGRAM_BOT_TOKEN=first-token\n' > "$serverHome/.glimmervoid/secrets.env"
: > "$commandLog"
writtenSecretsOutput="$(runInstall "$serverHome" server)"
check "a written secrets file restarts the service" logHas "systemctl --user restart glimmervoid"
check "the secrets restart is reported" \
  outputMatches "$writtenSecretsOutput" '\[ ok \].*glimmervoid service.*restarted'
: > "$commandLog"
settledSecretsOutput="$(runInstall "$serverHome" server)"
check "a settled secrets file restarts nothing" logLacks "restart glimmervoid"
check "a settled secrets file reports no change" reportsNoChanges "$settledSecretsOutput"

printf 'GLIMMERVOID_TELEGRAM_BOT_TOKEN=rotated-token\n' > "$serverHome/.glimmervoid/secrets.env"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a rotated secret restarts the service" logHas "systemctl --user restart glimmervoid"
check "no secret value reaches the recorded service input token" \
  bash -c '! grep -q "rotated-token" "$1"' _ \
  "$serverHome/.local/state/dotfiles/glimmervoid-service-inputs-record"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a settled rotated secret restarts nothing" logLacks "restart glimmervoid"

serverStubState="$stubState/$(basename -- "$serverHome")"
insideServiceCgroup="$sandboxTemp/inside-glimmervoid.cgroup"
printf '0::/user.slice/user-1000.slice/user@1000.service/app.slice/glimmervoid.service\n' > "$insideServiceCgroup"
serviceRestartPendingMarker="$serverHome/.local/state/dotfiles/systemd-glimmervoid-pending"
serveOwnershipRecord="$serverHome/.local/state/dotfiles/glimmervoid-serve-owned"
check "the hosted run starts from a route on the old remote port" \
  grep -qx '3001' "$serverStubState/serve-port"
"$realNodePath" -e '
const fs = require("fs");
const configPath = process.argv[1];
const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
config.port = 3020;
config.remote.port = 3021;
fs.writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
' "$serverHome/.glimmervoid/config.json"
printf 'http://127.0.0.1:3020/\nhttp://127.0.0.1:3021/\n' > "$serverStubState/ports-with-no-listener"
: > "$commandLog"
insideServiceStatus=0
insideServiceOutput="$(DOTFILES_CGROUP_FILE="$insideServiceCgroup" runInstall "$serverHome" server)" \
  || insideServiceStatus=$?
check "a run hosted by the service never restarts it" logLacks "restart glimmervoid"
check "a run hosted by the service leaves the running unit on its loaded caps until the owed restart" logLacks "daemon-reload"
check "a run hosted by the service hands nothing to a detached unit" logLacks "systemd-run"
check "the owed restart is reported" \
  outputMatches "$insideServiceOutput" '\[ ok \].*glimmervoid service.*restart owed'
check "the owed restart is recorded as pending state" test -f "$serviceRestartPendingMarker"
check "a run hosted by the service probes no port the owed restart has yet to open" \
  logLacks "http://127.0.0.1:3020/"
check "a run hosted by the service probes no remote port the owed restart has yet to open" \
  logLacks "http://127.0.0.1:3021/"
check "the skipped probe is reported on the health label" \
  outputMatches "$insideServiceOutput" '\[ -- \].*glimmervoid health.*waits on the owed glimmervoid restart'
check "a skipped probe blames the service for no missing local listener" \
  outputLacks "$insideServiceOutput" "no HTTP 200 from"
check "a skipped probe blames the service for no missing remote listener" \
  outputLacks "$insideServiceOutput" "no HTTP 401 from"
check "a run hosted by the service publishes no route" logLacks "serve --bg"
check "a route stranded on the old remote port is withdrawn" logHas "tailscale serve --https=443 off"
check "the stranded route withdrawal names the owed restart" \
  outputHas "$insideServiceOutput" 'route removed, the glimmervoid restart is owed'
check "the withdrawn route is gone from serve status" test ! -f "$serverStubState/serve-port"
check "the withdrawn route leaves no ownership record behind" test ! -e "$serveOwnershipRecord"
check "the withheld route names the owed restart" \
  outputMatches "$insideServiceOutput" '\[warn\].*Tailscale serve.*owed'
check "the withheld route sends its owner to a run from outside the service" \
  outputHas "$insideServiceOutput" "run dot from outside the service rather than systemctl --user restart glimmervoid"
check "a withheld route exits non-zero" test "$insideServiceStatus" -eq 1
rm -f "$serverStubState/ports-with-no-listener"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "the next run from outside the service pays the owed restart" \
  logHas "systemctl --user restart glimmervoid"
check "the run that pays the owed restart reloads the unit first" logHas "systemctl --user daemon-reload"
check "a paid restart clears the pending state" test ! -e "$serviceRestartPendingMarker"
check "the run that pays the owed restart probes the local listener" \
  logHas "http://127.0.0.1:3020/"
check "the run that pays the owed restart probes the remote listener" \
  logHas "http://127.0.0.1:3021/"
check "the run that pays the owed restart publishes the route" \
  logHas "tailscale serve --bg 3021"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a paid restart is not owed again on the next run" logLacks "restart glimmervoid"

insideSessionScopeCgroup="$sandboxTemp/inside-glimmervoid-session.cgroup"
printf '0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-glimmervoid.slice/app-glimmervoid-sessions.slice/glimmervoid-session-0a1b-2c3d.scope\n' > "$insideSessionScopeCgroup"
printf 'GLIMMERVOID_TELEGRAM_BOT_TOKEN=rotated-inside-a-session\n' > "$serverHome/.glimmervoid/secrets.env"
: > "$commandLog"
insideSessionScopeOutput="$(DOTFILES_CGROUP_FILE="$insideSessionScopeCgroup" runInstall "$serverHome" server)"
check "a run from a session scope bound to the service never restarts it" logLacks "restart glimmervoid"
check "a run from a session scope leaves the running unit on its loaded caps until the owed restart" logLacks "daemon-reload"
check "a run from a session scope reports the owed restart" \
  outputMatches "$insideSessionScopeOutput" '\[ ok \].*glimmervoid service.*restart owed'
runInstall "$serverHome" server > /dev/null

printf 'a11a11a11a11a11a11a11a11a11a11a11a11a11a\n' > "$stubState/$(basename -- "$serverHome")/app-head"
: > "$commandLog"
settledInputsOutput="$(runInstall "$serverHome" server)"
check "a moved source checkout restarts nothing" logLacks "restart glimmervoid"
check "an unchanged config with a moved source checkout reports no change" reportsNoChanges "$settledInputsOutput"
check "what the service was started from is recorded under the shared state directory" \
  test -f "$serverHome/.local/state/dotfiles/glimmervoid-service-inputs-record"
check "nothing is recorded beside the unit systemd reads" \
  bash -c '! compgen -G "$(dirname -- "$1")/.*dotfiles*"' _ "$serverUnitPath"

cat > "$stubBin/systemctl" <<STUB
#!/usr/bin/env bash
if [[ "\${2:-}" == "restart" ]]; then
  printf 'GLIMMERVOID_TELEGRAM_BOT_TOKEN=written-mid-restart\nGLIMMERVOID_POSTHOG_API_KEY=written-mid-restart\n' \
    > "$serverHome/.glimmervoid/secrets.env"
fi
exec "$stubState/available/systemctl" "\$@"
STUB
chmod +x "$stubBin/systemctl"
printf 'GLIMMERVOID_TELEGRAM_BOT_TOKEN=rotated-before-race\n' > "$serverHome/.glimmervoid/secrets.env"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
provideCommand systemctl
check "a secret rotated under a racing restart is restarted" logHas "systemctl --user restart glimmervoid"
: > "$commandLog"
runInstall "$serverHome" server > /dev/null
check "a secrets file written during the restart still owes the next run a restart" \
  logHas "systemctl --user restart glimmervoid"
: > "$commandLog"
settledAfterRaceOutput="$(runInstall "$serverHome" server)"
check "the run that pays the raced restart settles the recorded inputs" \
  reportsNoChanges "$settledAfterRaceOutput"

serviceInputsRecord="$serverHome/.local/state/dotfiles/glimmervoid-service-inputs-record"
serviceInputsRecordTarget="$toolingHome/service-inputs-record-target"
mv "$serviceInputsRecord" "$serviceInputsRecordTarget"
ln -s "$serviceInputsRecordTarget" "$serviceInputsRecord"
: > "$commandLog"
symlinkedServiceInputsStatus=0
symlinkedServiceInputsOutput="$(runInstall "$serverHome" server)" || symlinkedServiceInputsStatus=$?
check "a symlinked service input record counts as changed" logHas "systemctl --user restart glimmervoid"
check "a symlinked service input record is refused when refreshed" \
  outputMatches "$symlinkedServiceInputsOutput" '\[warn\].*not a regular file'
check "a symlinked service input record makes the topic exit non-zero" \
  test "$symlinkedServiceInputsStatus" -eq 1
check "the service input record target is left unchanged" \
  test -s "$serviceInputsRecordTarget"
rm -f "$serviceInputsRecord"
mv "$serviceInputsRecordTarget" "$serviceInputsRecord"

printf '[Unit]\nDescription=hand written\n' > "$serverUnitPath"
: > "$commandLog"
handEditOutput="$(runInstall "$serverHome" server)"
check "a hand edited unit is backed up" \
  bash -c 'compgen -G "$1.pre-dotfiles.bak*" > /dev/null' _ "$serverUnitPath"
check "the backup keeps what was there" \
  bash -c 'grep -q "hand written" "$1".pre-dotfiles.bak' _ "$serverUnitPath"
check "the rendered unit replaces the hand edit" \
  grep -qx 'ExecStart=%h/.glimmervoid/bin/glimmervoid' "$serverUnitPath"
check "replacing the unit restarts the service" outputMatches "$handEditOutput" '\[ ok \].*glimmervoid service.*restarted'

: > "$commandLog"
mkdir -p "$stubState/$(basename -- "$serverHome")"
touch "$stubState/$(basename -- "$serverHome")/systemd-unreachable"
unreachableStatus=0
unreachableOutput="$(runInstall "$serverHome" server)" || unreachableStatus=$?
check "an unreachable user manager warns" \
  outputMatches "$unreachableOutput" '\[warn\].*user service manager not reachable'
check "an unreachable user manager starts nothing" logLacks "enable --now"
check "an unreachable user manager exits non-zero" test "$unreachableStatus" -eq 1
rm -f "$stubState/$(basename -- "$serverHome")/systemd-unreachable"
