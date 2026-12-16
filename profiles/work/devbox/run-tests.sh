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
runName="$(basename -- "$localCheckout")"
runName="${runName//[^A-Za-z0-9._-]/-}"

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
runName="$1"
baseCommit="$2"
pollSeconds="$3"
shift 3
boxCheckout="$HOME/posthog"
mkdir -p "$HOME/.cache/devbox-test-runs"
runsDirectory="$(cd -- "$HOME/.cache/devbox-test-runs" && pwd -P)"
boxWorktree="$runsDirectory/$runName"
otherPytestRunPattern='^[^ ]*[Pp]ython[^ ]* (.* )?(-m pytest|[^ ]*/pytest)( |$)'

removeBoxWorktree() {
  [[ -e "$boxWorktree" ]] || return 0
  if [[ "$(git -C "$boxWorktree" rev-parse --show-toplevel 2> /dev/null)" != "$boxWorktree" ]]; then
    printf 'run-tests: %s is not a worktree this script made; move it away\n' "$boxWorktree" >&2
    return 1
  fi
  git -C "$boxWorktree" reset --quiet --hard
  git -C "$boxWorktree" clean -fdq
  git -C "$boxCheckout" worktree remove "$boxWorktree"
}

exec 9> "$runsDirectory/lock"
if ! flock --nonblock 9; then
  printf 'run-tests: waiting for another run-tests run on the box\n' >&2
  flock 9
fi
trap removeBoxWorktree EXIT
removeBoxWorktree
git -C "$boxCheckout" worktree prune
git -C "$boxCheckout" cat-file -e "$baseCommit^{commit}" 2> /dev/null || git -C "$boxCheckout" fetch --quiet origin
git -c core.hooksPath=/dev/null -C "$boxCheckout" worktree add --quiet --detach "$boxWorktree" "$baseCommit"
git -C "$boxWorktree" apply --whitespace=nowarn --allow-empty -
if pgrep -f "$otherPytestRunPattern" > /dev/null; then
  printf 'run-tests: waiting for another pytest run on the box\n' >&2
fi
while pgrep -f "$otherPytestRunPattern" > /dev/null; do
  sleep "$pollSeconds"
done
cd -- "$boxWorktree"
GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=commit.gpgsign GIT_CONFIG_VALUE_0=false \
  flox activate -d "$boxCheckout" -- bash -c 'exec python -m pytest -n 1 -p no:cacheprovider "$@"' run-tests "$@" < /dev/null 9>&-
BOX_SCRIPT
)"
if [[ -n "${CODER_WORKSPACE_NAME:-}" ]]; then
  deadlineSeconds="${DEVBOX_SSH_DEADLINE_SECONDS:-1200}"
  testStatus=0
  timeout --kill-after=10 "$deadlineSeconds" \
    bash -c "$boxScript" run-tests "$runName" "$baseCommit" "$devboxSshDeadlinePollSeconds" "$@" < "$patchPath" || testStatus=$?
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
runDevboxSsh bash -c "$quotedBoxScript" run-tests "$runName" "$baseCommit" "$devboxSshDeadlinePollSeconds" "${quotedPytestArguments[@]}" < "$patchPath" || testStatus=$?
exit "$testStatus"
