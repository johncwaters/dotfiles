devboxTopicDirectory="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
dotfilesCheckout="${dotfilesRepo:-$(cd -- "$devboxTopicDirectory/.." && pwd)}"
devboxLookupUnauthenticated=3
devboxLookupOutage=4
devboxCoderOutagePattern='Get "[^"]*": |non-JSON response|[Ii]nternal error|Bad Gateway|Gateway Time-out|Service Unavailable|shutting down|connection refused|connection reset|dial tcp|i/o timeout|handshake timeout|no such host|context deadline exceeded'
devboxFallbackReleaseStatus=75
devboxLogCapBytes="${DEVBOX_LOG_CAP_BYTES:-1048576}"
devboxEnsureAgentLabel=dev.dotfiles.devbox.ensure
devboxFailedBuildRetryDelaySeconds=1800
source "$devboxTopicDirectory/../script/lib/profile.sh"

readDevboxProfile() {
  local dotfilesRepo="$dotfilesCheckout"
  local activeProfile="${profileName:-$(resolveProfileName || true)}"
  [[ -n "$activeProfile" ]] || return 1
  devboxProfileName="$activeProfile"
  devboxProfileDirectory="$devboxTopicDirectory/../profiles/$activeProfile"
  [[ -f "$devboxProfileDirectory/devbox/provision.sh" ]] || return 1
  devboxDeploymentUrl="$(readProfileSetting "$devboxProfileDirectory/coder.json" deploymentUrl)" || return 1
  devboxWorkspaceDomain="$(readProfileSetting "$devboxProfileDirectory/coder.json" workspaceDomain)" || return 1
}

resolveDevboxWorkspace() {
  devboxSkipReason=""
  if ! readDevboxProfile; then
    devboxSkipReason="no profile deployment configured"
    return 1
  fi
  devboxCoderPath="$HOME/.local/bin/coder"
  if [[ ! -x "$devboxCoderPath" ]]; then
    devboxSkipReason="Coder CLI absent"
    return 1
  fi
  local identityJson coderErrorPath whoamiError
  if ! coderErrorPath="$(mktemp "${TMPDIR:-/tmp}/dotfiles-coder-error.XXXXXX")"; then
    printf 'devbox: cannot create a temporary file for coder errors\n' >&2
    return 2
  fi
  if ! identityJson="$("$devboxCoderPath" whoami --output json 2>"$coderErrorPath")"; then
    whoamiError="$(tr -s '\n' ' ' < "$coderErrorPath")"
    whoamiError="${whoamiError% }"
    rm -f -- "$coderErrorPath"
    if [[ "$whoamiError" =~ $devboxCoderOutagePattern ]]; then
      devboxSkipReason="Coder unreachable; coder said: $whoamiError"
      return "$devboxLookupOutage"
    fi
    devboxSkipReason="coder whoami failed; run coder login ${devboxDeploymentUrl}; coder said: ${whoamiError:-nothing}"
    return "$devboxLookupUnauthenticated"
  fi
  if ! command -v node >/dev/null 2>&1; then
    rm -f -- "$coderErrorPath"
    printf 'devbox: node is required to read Coder workspace metadata\n' >&2
    return 2
  fi
  local coderUsername
  if ! coderUsername="$(printf '%s' "$identityJson" | node -e '
    const parsedIdentity = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    const identity = Array.isArray(parsedIdentity) ? parsedIdentity[0] : parsedIdentity;
    if (!identity) process.exit(1);
    if (typeof identity.username !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/.test(identity.username)) process.exit(1);
    console.log(identity.username);
  ')"; then
    rm -f -- "$coderErrorPath"
    printf 'devbox: cannot read Coder username\n' >&2
    return 2
  fi
  devboxWorkspaceName="devbox-$coderUsername"
  local workspacesJson listError
  if ! workspacesJson="$("$devboxCoderPath" list --output json 2>"$coderErrorPath")"; then
    listError="$(tr -s '\n' ' ' < "$coderErrorPath")"
    listError="${listError% }"
    rm -f -- "$coderErrorPath"
    devboxSkipReason="Coder unreachable; coder list said: ${listError:-nothing}"
    return "$devboxLookupOutage"
  fi
  rm -f -- "$coderErrorPath"
  local workspaceBuildSummary
  if ! workspaceBuildSummary="$(printf '%s' "$workspacesJson" | node -e '
    const workspaces = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    if (!Array.isArray(workspaces)) process.exit(1);
    const workspace = workspaces.find((workspace) => workspace.name === process.argv[1] && (!workspace.owner_name || workspace.owner_name === process.argv[2]));
    if (!workspace) process.exit(0);
    const buildCompletedAt = Date.parse(workspace.latest_build.job?.completed_at ?? "");
    const buildAgeSeconds = Number.isNaN(buildCompletedAt) ? -1 : Math.floor((Date.now() - buildCompletedAt) / 1000);
    console.log(workspace.latest_build.status, workspace.latest_build.transition ?? "unknown", buildAgeSeconds, workspace.outdated === true ? 1 : 0);
  ' "$devboxWorkspaceName" "$coderUsername")"; then
    printf 'devbox: cannot read Coder workspace status\n' >&2
    return 2
  fi
  read -r devboxWorkspaceStatus devboxLatestBuildTransition devboxLatestBuildAgeSeconds devboxWorkspaceIsOutdated <<< "$workspaceBuildSummary"
  if [[ -z "$devboxWorkspaceStatus" ]]; then
    devboxSkipReason="no workspace named $devboxWorkspaceName"
    return 1
  fi
  devboxDashboardUrl="https://3457--dev--$devboxWorkspaceName--$coderUsername.${devboxWorkspaceDomain}/"
}

# A hung coder ssh holds an agent connection, and Coder bumps the deadline on any connection, so the box never autostops; macOS sleep(1) pauses while the Mac sleeps, so the watchdog polls the wall clock.
# coder ssh prints its outdated-template banner on every call when stderr is a TTY (coder cli/ssh.go), so stderr goes through a pipe.
devboxSshDeadlineStatus=3
devboxSshDeadlinePollSeconds=5

runDevboxSsh() {
  local deadlineSeconds="${DEVBOX_SSH_DEADLINE_SECONDS:-1200}"
  CODER_SSH_DISABLE_AUTOSTART=true CODER_SSH_USAGE_APP=disable "$devboxCoderPath" ssh "$devboxWorkspaceName" -- "$@" <&0 2> >(cat >&2) &
  local sshPid=$!
  (
    local pollSleepPid=""
    trap 'kill "$pollSleepPid" 2>/dev/null; exit 0' TERM
    local deadlineEpochSeconds nowEpochSeconds remainingSeconds
    printf -v deadlineEpochSeconds '%(%s)T' -1
    ((deadlineEpochSeconds += deadlineSeconds))
    while printf -v nowEpochSeconds '%(%s)T' -1; ((nowEpochSeconds < deadlineEpochSeconds)); do
      remainingSeconds=$((deadlineEpochSeconds - nowEpochSeconds))
      sleep "$((remainingSeconds < devboxSshDeadlinePollSeconds ? remainingSeconds : devboxSshDeadlinePollSeconds))" &
      pollSleepPid=$!
      wait "$pollSleepPid"
    done
    trap '' TERM
    kill -9 "$sshPid"
    exit "$devboxSshDeadlineStatus"
  ) </dev/null >/dev/null 2>&1 &
  local watchdogPid=$!
  local sshStatus=0
  wait "$sshPid" 2>/dev/null || sshStatus=$?
  kill "$watchdogPid" 2>/dev/null
  local watchdogStatus=0
  wait "$watchdogPid" 2>/dev/null || watchdogStatus=$?
  if ((watchdogStatus == devboxSshDeadlineStatus)); then
    printf 'devbox: coder ssh ran past %s seconds; killed\n' "$deadlineSeconds" >&2
  fi
  return "$sshStatus"
}

# Under launchd SSH_AUTH_SOCK names Apple's agent, which never holds the Secretive signing key.
devboxSecretiveSocketPath="$HOME/Library/Containers/com.maxgoedjen.Secretive.SecretAgent/Data/socket.ssh"
devboxSecureEnclaveProviderPath=/usr/lib/ssh-keychain.dylib
devboxHogliSecureEnclaveKeyPath="$HOME/.ssh/id_ecdsa_sk_git_signing"

devboxSecureEnclaveAddDeadlineSeconds="${DEVBOX_SECURE_ENCLAVE_ADD_DEADLINE_SECONDS:-10}"

canForwardSecureEnclaveKey() {
  [[ "${SSH_AUTH_SOCK:-}" == */com.apple.launchd.*/Listeners ]] || return 1
  [[ -f "$devboxHogliSecureEnclaveKeyPath" && -f "$devboxSecureEnclaveProviderPath" ]]
}

loadSecureEnclaveKeyIntoLaunchdAgent() {
  if ! perl -e 'alarm shift; exec @ARGV' "$devboxSecureEnclaveAddDeadlineSeconds" \
    /usr/bin/ssh-add -q -S "$devboxSecureEnclaveProviderPath" "$devboxHogliSecureEnclaveKeyPath" </dev/null; then
    printf 'devbox: could not load the Secure Enclave signing key into the launchd ssh-agent within %s seconds\n' "$devboxSecureEnclaveAddDeadlineSeconds" >&2
    return 1
  fi
  printf '%s\n' "$SSH_AUTH_SOCK"
}

devboxForwardedAgentSocket() {
  if canForwardSecureEnclaveKey; then
    loadSecureEnclaveKeyIntoLaunchdAgent
    return
  fi
  local inheritedSocket="${SSH_AUTH_SOCK:-}"
  if [[ -n "$inheritedSocket" && "$inheritedSocket" != */com.apple.launchd.*/Listeners ]]; then
    printf '%s\n' "$inheritedSocket"
    return 0
  fi
  if [[ -S "$devboxSecretiveSocketPath" ]]; then
    printf '%s\n' "$devboxSecretiveSocketPath"
    return 0
  fi
  printf '%s\n' "$inheritedSocket"
}

isDevboxForwardHour() {
  [[ "${DEVBOX_FORWARD_ANY_HOUR:-}" == 1 ]] && return 0
  local weekday hour
  read -r weekday hour < <(date '+%u %H')
  ((weekday <= 5 && 10#$hour >= 5 && 10#$hour < 19))
}

# Coder never autostarts a failed workspace and the workspace template sets no failure_ttl, so ensure retries it.
isDevboxFailedBuildRetryable() {
  [[ "$devboxWorkspaceStatus" == failed ]] || return 1
  [[ "$devboxLatestBuildTransition" != delete ]] || return 1
  ((devboxLatestBuildAgeSeconds >= devboxFailedBuildRetryDelaySeconds))
}

startDevbox() {
  "$devboxCoderPath" start "$devboxWorkspaceName" --yes || return
  provisionDevbox
}

rebuildOrStartDevbox() {
  if [[ "$devboxWorkspaceIsOutdated" == 1 ]]; then
    "$devboxCoderPath" update "$devboxWorkspaceName"
    return
  fi
  case "$devboxWorkspaceStatus" in
    stopped | failed) "$devboxCoderPath" start "$devboxWorkspaceName" --yes; return ;;
    running | starting) return 0 ;;
  esac
  printf 'devbox: workspace is %s; cannot update\n' "$devboxWorkspaceStatus" >&2
  return 1
}

# dot exits 0 when its devbox topic only warned or skipped a starting box, so update provisions itself before restarting.
updateDevbox() {
  rebuildOrStartDevbox || return
  "$dotfilesCheckout/bin/dot" || return
  local provisionStatus=0
  provisionDevbox || provisionStatus=$?
  ((provisionStatus == 0 || provisionStatus == devboxFallbackReleaseStatus)) || return "$provisionStatus"
  pushDevboxScript restart
}

removeSocketLeftByKilledForward() {
  rm -f -- "$1"
}

requestLaptopLinkUnlessHeld() {
  local controlSocketPath="$1"
  ssh -S "$controlSocketPath" -O forward -R 127.0.0.1:3458:127.0.0.1:3458 "coder.$devboxWorkspaceName" < /dev/null
}

holdDevboxAgentForward() {
  local forwardedAgentSocket
  forwardedAgentSocket="$(devboxForwardedAgentSocket)"
  if [[ -z "$forwardedAgentSocket" ]]; then
    printf 'devbox: no ssh agent to forward\n' >&2
    return 1
  fi
  local heartbeatDeadlineSeconds="${DEVBOX_FORWARD_HEARTBEAT_DEADLINE_SECONDS:-45}"
  local controlSocketPath="$HOME/.ssh/devbox-forward-agent.sock"
  removeSocketLeftByKilledForward "$controlSocketPath"
  local heartbeat
  coproc forwardSession {
    SSH_AUTH_SOCK="$forwardedAgentSocket" CODER_SSH_DISABLE_AUTOSTART=true CODER_SSH_USAGE_APP=disable \
      exec ssh -T -o BatchMode=yes -o ServerAliveInterval=5 -o ServerAliveCountMax=2 -L 3457:127.0.0.1:3457 -M -S "$controlSocketPath" "coder.$devboxWorkspaceName" \
      'while timeout 10 ssh-add -l >/dev/null 2>&1; do echo alive; sleep 15; done'
  }
  local forwardSessionPid="$forwardSession_PID"
  while IFS= read -r -t "$heartbeatDeadlineSeconds" -u "${forwardSession[0]}" heartbeat; do
    requestLaptopLinkUnlessHeld "$controlSocketPath" &
  done
  # A hung forward ssh ignores SIGTERM, so only SIGKILL frees launchd to reconnect.
  kill -9 "$forwardSessionPid" 2>/dev/null
  wait "$forwardSessionPid" 2>/dev/null
  printf 'devbox: agent forward stopped answering; reconnecting\n' >&2
  return 1
}

pushDevboxScript() {
  local remoteArguments=("${1:-provision}" "$devboxWorkspaceDomain")
  if [[ "${1:-}" == pair ]]; then
    local pairingLabel="${2:-}"
    local apostropheReplacement="'\"'\"'"
    pairingLabel="${pairingLabel//\'/$apostropheReplacement}"
    remoteArguments+=("'$pairingLabel'")
  fi
  runDevboxSsh bash -s -- \
    "${remoteArguments[@]}" < "$devboxProfileDirectory/devbox/provision.sh"
}

convergeDevboxDotfiles() {
  if ! pushDevboxScript dotfiles; then
    printf '[warned] dotfiles: box converge did not finish\n'
    return 1
  fi
  pushDevboxScript sync-repos
}

provisionDevbox() {
  local prepareStatus=0
  pushDevboxScript prepare || prepareStatus=$?
  if ((prepareStatus != 0 && prepareStatus != devboxFallbackReleaseStatus)); then
    return "$prepareStatus"
  fi
  convergeDevboxDotfiles || true
  pushDevboxScript provision || return
  return "$prepareStatus"
}

rotateDevboxJobLog() {
  [[ -f "$DEVBOX_LOG_PATH" ]] || return 0
  local logSizeBytes
  logSizeBytes="$(wc -c < "$DEVBOX_LOG_PATH")" || return 0
  ((logSizeBytes > devboxLogCapBytes)) || return 0
  mv -f -- "$DEVBOX_LOG_PATH" "$DEVBOX_LOG_PATH.1"
}

notifyNewDevboxWarnings() {
  declare -F noteWarned >/dev/null || source "$devboxTopicDirectory/../script/lib/log.sh"
  declare -F writeDotfilesState >/dev/null || source "$devboxTopicDirectory/../script/lib/state.sh"
  local currentWarnings savedWarnings newWarnings
  currentWarnings="$(printf '%s\n' "$@" | LC_ALL=C sort -u | sed '/^$/d')"
  savedWarnings="$(readDotfilesState devbox-warnings)" || savedWarnings=""
  [[ "$currentWarnings" != "$savedWarnings" ]] || return 0
  newWarnings="$(LC_ALL=C comm -13 <(printf '%s\n' "$savedWarnings") <(printf '%s\n' "$currentWarnings") | sed '/^$/d')"
  writeDotfilesState devbox-warnings "$currentWarnings"
  [[ -n "$newWarnings" ]] || return 0
  local newWarningLines
  mapfile -t newWarningLines <<< "$newWarnings"
  osascript -e 'on run argv' -e 'display notification (item 2 of argv) with title (item 1 of argv)' -e 'end run' \
    "devbox: ${#newWarningLines[@]} new warning(s)" "${newWarningLines[0]}" >/dev/null 2>&1 || true
}

stampDevboxJobLines() {
  local boxWarningsPath="$1"
  local jobLine
  local hasBoxReport=0
  local boxWarnings=()
  while IFS= read -r jobLine || [[ -n "$jobLine" ]]; do
    [[ "$jobLine" =~ ^\[[a-z]+\]\  ]] && hasBoxReport=1
    [[ "$jobLine" == '[warned] '* ]] && boxWarnings+=("$jobLine")
    if [[ "$jobLine" == '[present] '* ]]; then
      continue
    fi
    printf '%(%Y-%m-%dT%H:%M:%S%z)T %s\n' -1 "$jobLine"
  done
  ((hasBoxReport)) || return 0
  printf '%s\n' "${boxWarnings[@]}" > "$boxWarningsPath"
}

notifyNewDevboxWarningsAfterFullRun() {
  local jobStatus="$1" boxWarningsPath="$2"
  [[ "${XPC_SERVICE_NAME:-}" == "$devboxEnsureAgentLabel" && -f "$boxWarningsPath" ]] || return 0
  ((jobStatus == 0 || jobStatus == devboxFallbackReleaseStatus)) || return 0
  local boxWarnings
  mapfile -t boxWarnings < "$boxWarningsPath"
  (notifyNewDevboxWarnings "${boxWarnings[@]}")
}

runDevboxJob() {
  rotateDevboxJobLog
  local boxWarningsPath="$DEVBOX_LOG_PATH.warnings"
  rm -f -- "$boxWarningsPath"
  dispatchDevboxCommand "$@" 2>&1 | stampDevboxJobLines "$boxWarningsPath" >> "$DEVBOX_LOG_PATH"
  local jobStatuses=("${PIPESTATUS[@]}")
  notifyNewDevboxWarningsAfterFullRun "${jobStatuses[0]}" "$boxWarningsPath" >> "$DEVBOX_LOG_PATH"
  rm -f -- "$boxWarningsPath"
  return "${jobStatuses[0]}"
}

runDevboxCommand() {
  if [[ -n "${DEVBOX_LOG_PATH:-}" ]]; then
    runDevboxJob "$@"
    return
  fi
  dispatchDevboxCommand "$@"
}

dispatchDevboxCommand() {
  local subcommand="${1:-status}"
  if (($# > 0)); then shift; fi
  case "$subcommand" in
    up | status | ensure | forward-agent)
      if (($# > 0)); then
        printf 'Usage: devbox %s\n' "$subcommand" >&2
        return 1
      fi
      ;;
    pair)
      if (($# > 1)); then
        printf 'Usage: devbox pair [label]\n' >&2
        return 1
      fi
      ;;
    restart-glimmervoid | update)
      if (($# > 1)) || [[ -n "${1:-}" && "$1" != --yes ]]; then
        printf 'Usage: devbox %s [--yes]\n' "$subcommand" >&2
        return 1
      fi
      if [[ "${1:-}" != --yes ]]; then
        local confirmation=""
        local confirmationPrompt='Restart glimmervoid and end all agent sessions? [y/N] '
        [[ "$subcommand" != update ]] || confirmationPrompt='Rebuild an outdated devbox, converge dotfiles, restart glimmervoid, and end all agent sessions? [y/N] '
        printf '%s' "$confirmationPrompt" >&2
        if ! IFS= read -r confirmation; then
          printf '\ndevbox: restart cancelled\n' >&2
          return 1
        fi
        case "$confirmation" in
          y | Y) ;;
          *) printf 'devbox: restart cancelled\n' >&2; return 1 ;;
        esac
      fi
      ;;
    *) printf 'Usage: devbox {up|update [--yes]|pair [label]|restart-glimmervoid [--yes]|status|ensure|forward-agent}\n' >&2; return 1 ;;
  esac
  # Overnight DarkWakes reconnecting here bump Coder activity, so the devbox never autostops.
  if [[ "$subcommand" == ensure || "$subcommand" == forward-agent ]] && ! isDevboxForwardHour; then
    [[ "$subcommand" == forward-agent ]] || printf 'devbox ensure: skipped; outside working hours\n'
    return 0
  fi
  local lookupStatus=0
  resolveDevboxWorkspace || lookupStatus=$?
  if [[ "$subcommand" == ensure ]] && ((lookupStatus == 1)); then
    printf 'devbox ensure: skipped; %s\n' "$devboxSkipReason"
    return 0
  fi
  if [[ "$subcommand" == ensure ]] && ((lookupStatus == devboxLookupOutage)); then
    printf 'devbox ensure: %s; retried next run\n' "$devboxSkipReason"
    return 0
  fi
  if [[ "$subcommand" == ensure ]] && ((lookupStatus == devboxLookupUnauthenticated)); then
    printf 'devbox ensure: %s\n' "$devboxSkipReason" >&2
    return 1
  fi
  if ((lookupStatus != 0)); then
    printf 'devbox: %s\n' "${devboxSkipReason:-workspace lookup failed}" >&2
    return 1
  fi
  case "$subcommand" in
    ensure)
      if isDevboxFailedBuildRetryable; then
        startDevbox
        return
      fi
      if [[ "$devboxWorkspaceStatus" != running ]]; then
        printf 'devbox ensure: skipped; workspace is %s\n' "$devboxWorkspaceStatus"
        return 0
      fi
      provisionDevbox
      return
      ;;
    up)
      case "$devboxWorkspaceStatus" in
        stopped | failed) startDevbox; return ;;
        running | starting) ;;
        *) printf 'devbox: workspace is %s; cannot provision\n' "$devboxWorkspaceStatus" >&2; return 1 ;;
      esac
      provisionDevbox
      return
      ;;
    update)
      updateDevbox
      return
      ;;
    status)
      printf 'workspace %s: %s\n' "$devboxWorkspaceName" "$devboxWorkspaceStatus"
      if [[ "$devboxWorkspaceStatus" != running ]]; then
        printf 'glimmervoid: not reachable\n%s\n' "$devboxDashboardUrl"
        return 0
      fi
      pushDevboxScript status
      return
      ;;
  esac
  if [[ "$devboxWorkspaceStatus" != running ]]; then
    printf 'devbox: workspace is %s; run devbox up\n' "$devboxWorkspaceStatus" >&2
    return 1
  fi
  case "$subcommand" in
    forward-agent) holdDevboxAgentForward ;;
    pair) pushDevboxScript pair "${1:-$(hostname)}" ;;
    restart-glimmervoid) pushDevboxScript restart ;;
  esac
}
