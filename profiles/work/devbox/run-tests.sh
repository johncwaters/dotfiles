#!/usr/bin/env bash
set -euo pipefail

if (($# == 0)); then
  printf 'Usage: run-tests.sh <pytest arguments>\n' >&2
  printf 'Run it inside a PostHog checkout. DEVBOX_SSH_DEADLINE_SECONDS bounds the whole run.\n' >&2
  exit 2
fi

scriptDirectory="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
profileName="$(basename -- "$(dirname -- "$scriptDirectory")")"
source "$scriptDirectory/../../../devbox/lib.sh"

posthogOriginPattern='[:/][Pp]ost[Hh]og/posthog(-private)?(\.git)?$'
originUrl="$(git remote get-url origin 2> /dev/null || true)"
if [[ ! "$originUrl" =~ $posthogOriginPattern ]]; then
  printf 'run-tests: run it inside a PostHog/posthog or PostHog/posthog-private checkout\n' >&2
  exit 2
fi
localCheckout="$(git rev-parse --show-toplevel)"
if ! baseCommit="$(git -C "$localCheckout" merge-base HEAD origin/HEAD 2> /dev/null)"; then
  printf 'run-tests: HEAD shares no commit with origin/HEAD; run git remote set-head origin -a, or git fetch --unshallow in a shallow clone\n' >&2
  exit 2
fi

temporaryDirectory="$(mktemp -d "${TMPDIR:-/tmp}/devbox-test-run.XXXXXX")"
trap 'rm -rf -- "$temporaryDirectory"' EXIT
scratchIndexPath="$temporaryDirectory/index"
patchPath="$temporaryDirectory/worktree.patch"
cp -- "$(git -C "$localCheckout" rev-parse --path-format=absolute --git-path index)" "$scratchIndexPath"
GIT_INDEX_FILE="$scratchIndexPath" git -C "$localCheckout" add -A
GIT_INDEX_FILE="$scratchIndexPath" git -C "$localCheckout" diff --cached --binary --full-index \
  --no-ext-diff --no-textconv --no-color --src-prefix=a/ --dst-prefix=b/ "$baseCommit" > "$patchPath"

boxScript="$(
  cat <<'BOX_SCRIPT'
set -euo pipefail
baseCommit="$1"
pollSeconds="$2"
shift 2
boxCheckout="$HOME/posthog"
mkdir -p "$HOME/.cache/devbox-test-runs"
runsDirectory="$(cd -- "$HOME/.cache/devbox-test-runs" && pwd -P)"
runFolder="$runsDirectory/run-$$"
testEnvironment="$runsDirectory/venv"
otherPytestRunPattern='^[^ ]*[Pp]ython[^ ]* (.* )?(-m pytest|[^ ]*/pytest)( |$)'

clearEveryRunFolder() {
  find "$runsDirectory" -path "$runsDirectory/run-*" -type d ! -perm -700 -exec chmod u+rwx {} \;
  rm -rf -- "$runsDirectory"/run-*
  git -C "$boxCheckout" worktree prune
}
waitForOtherPytestRuns() {
  if ! pgrep -f "$otherPytestRunPattern" > /dev/null; then
    return
  fi
  printf 'run-tests: waiting for another pytest run on the box\n' >&2
  while pgrep -f "$otherPytestRunPattern" > /dev/null; do
    sleep "$pollSeconds"
  done
}

exec 9> "$runsDirectory/lock"
if ! flock --nonblock 9; then
  printf 'run-tests: waiting for another run-tests run on the box\n' >&2
  flock 9
fi
waitForOtherPytestRuns
trap clearEveryRunFolder EXIT
trap 'exit 143' TERM
clearEveryRunFolder
git -C "$boxCheckout" cat-file -e "$baseCommit^{commit}" 2> /dev/null || git -C "$boxCheckout" fetch --quiet origin
git -c core.hooksPath=/dev/null -C "$boxCheckout" worktree add --quiet --detach "$runFolder" "$baseCommit"
git -C "$runFolder" apply --whitespace=nowarn --allow-empty -
credentialFreeEnvironment=(GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=commit.gpgsign GIT_CONFIG_VALUE_0=false)
for variableName in HOME USER LOGNAME SHELL PATH LANG TERM TMPDIR; do
  if [[ -n "${!variableName:-}" ]]; then
    credentialFreeEnvironment+=("$variableName=${!variableName}")
  fi
done
waitForOtherPytestRuns
# Activation installs the current folder's packages into the main checkout's venv, so activating
# from the run folder leaves that venv pointing at a folder this script deletes. Activation also
# resets UV_PROJECT_ENVIRONMENT, so only a command inside it can choose another venv.
# It also loads the current folder's .env, and the main checkout's can hold real keys, so tests
# load the tested tree's example settings instead.
cd -- "$boxCheckout"
env -i "${credentialFreeEnvironment[@]}" POSTHOG_SKIP_DOTENV=1 \
  flox activate -d "$boxCheckout" -- bash -c '
    set -euo pipefail
    export UV_PROJECT_ENVIRONMENT="$1"
    cd -- "$2"
    shift 2
    cp .env.example .env
    set -o allexport
    source ./.env
    set +o allexport
    exec uv run --exact --quiet python -m pytest -n 1 -p no:cacheprovider "$@"
  ' run-tests "$testEnvironment" "$runFolder" "$@" < /dev/null 9>&-
BOX_SCRIPT
)"
deadlineSeconds="${DEVBOX_SSH_DEADLINE_SECONDS:-1200}"
if [[ -n "${CODER_WORKSPACE_NAME:-}" ]]; then
  testStatus=0
  timeout --kill-after=10 "$deadlineSeconds" \
    bash -c "$boxScript" run-tests "$baseCommit" "$devboxSshDeadlinePollSeconds" "$@" < "$patchPath" || testStatus=$?
  if ((testStatus == 124)); then
    printf 'run-tests: ran past %s seconds; killed\n' "$deadlineSeconds" >&2
    exit "$devboxSshDeadlineStatus"
  fi
  exit "$testStatus"
fi

lookupStatus=0
resolveDevboxWorkspace || lookupStatus=$?
if ((lookupStatus != 0)); then
  printf 'run-tests: %s\n' "${devboxSkipReason:-workspace lookup failed}" >&2
  exit 2
fi
if [[ "$devboxWorkspaceStatus" != running ]]; then
  printf 'run-tests: workspace is %s; run devbox up\n' "$devboxWorkspaceStatus" >&2
  exit 2
fi

printf -v quotedBoxScript '%q' "$boxScript"
quotedPytestArguments=()
for pytestArgument in "$@"; do
  printf -v quotedPytestArgument '%q' "$pytestArgument"
  quotedPytestArguments+=("$quotedPytestArgument")
done

testStatus=0
runDevboxSsh timeout --kill-after=10 "$deadlineSeconds" \
  bash -c "$quotedBoxScript" run-tests "$baseCommit" "$devboxSshDeadlinePollSeconds" "${quotedPytestArguments[@]}" < "$patchPath" || testStatus=$?
exit "$testStatus"
