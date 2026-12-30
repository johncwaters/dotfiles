#!/usr/bin/env bash
set -euo pipefail

testDirectory="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repoRoot="$(cd -- "$testDirectory/.." && pwd)"
export DOTFILES_PLATFORM=linux
source "$repoRoot/test/harness.sh"

startStubbedSandbox devbox-run-tests
sandboxRealPath="$(cd -- "$sandbox" && pwd -P)"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.com
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.com

originRepository="$sandbox/origin/PostHog/posthog.git"
seedCheckout="$sandbox/seed"
runsDirectory="$sandboxRealPath/.cache/devbox-test-runs"
killedRunFolder="$runsDirectory/run-killed"
git init --quiet --bare --initial-branch=master "$originRepository"
git init --quiet --initial-branch=master "$seedCheckout"
printf 'tracked\n' > "$seedCheckout/tracked.txt"
printf 'EXAMPLE_SETTING="from the tested tree"\n' > "$seedCheckout/.env.example"
git -C "$seedCheckout" add tracked.txt .env.example
git -C "$seedCheckout" -c commit.gpgsign=false commit --quiet -m seed
git -C "$seedCheckout" push --quiet "$originRepository" master
for checkoutName in posthog first-worktree second-worktree; do
  git clone --quiet "$originRepository" "$sandbox/$checkoutName"
done
printf 'local change\n' > "$sandbox/first-worktree/untracked.txt"
printf 'MAIN_CHECKOUT_KEY=fake-main-checkout-value\n' > "$sandbox/posthog/.env"

writeProgram() {
  cat > "$stubBin/$1"
  chmod +x "$stubBin/$1"
}
writeProgram flock <<'STUB'
#!/usr/bin/env bash
exit 0
STUB
writeProgram pgrep <<'STUB'
#!/usr/bin/env bash
rm -- "$HOME/other-pytest" 2> /dev/null
STUB
writeProgram timeout <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$2" > "$HOME/box-deadline"
shift 2
[[ -e "$HOME/deadline-passes" ]] || exec "$@"
set -m
"$@" <&0 &
until [[ -e "$HOME/flox-started" ]]; do sleep 0.1; done
kill -TERM "$!"
sleep 0.3
kill -TERM -- "-$!"
wait "$!"
exit 124
STUB
mkdir -p "$sandbox/.local/bin"
cat > "$sandbox/.local/bin/coder" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  whoami) printf '[{"username":"fixture"}]\n' ;;
  list) printf '[{"name":"devbox-fixture","latest_build":{"status":"running"}}]\n' ;;
  ssh) shift 3; cd -- "$HOME"; exec bash -c "$*" ;;
esac
STUB
chmod +x "$sandbox/.local/bin/coder"
writeProgram flox <<'STUB'
#!/usr/bin/env bash
if [[ -e "$HOME/other-pytest" ]]; then printf 'two pytest runs at once\n'; fi
if [[ -e "$HOME/deadline-passes" ]]; then
  touch "$HOME/flox-started"
  exec sleep 20
fi
env
activationStatus="$(cat "$HOME/flox-status")"
((activationStatus == 0)) || exit "$activationStatus"
export UV_PROJECT_ENVIRONMENT="$3/.flox/cache/venv"
uv sync
if [[ "${POSTHOG_SKIP_DOTENV:-}" != 1 ]]; then
  set -o allexport
  source ./.env
  set +o allexport
fi
shift 4
exec "$@"
STUB
writeProgram uv <<'STUB'
#!/usr/bin/env bash
uvCommand="$1"
shift
while [[ "${1:-}" == --* ]]; do
  if [[ "$1" == --directory ]]; then
    cd -- "$2"
    shift
  fi
  shift
done
printf '%s from %s\n' "$UV_PROJECT_ENVIRONMENT" "$PWD" >> "$HOME/installs"
if [[ -e "$HOME/install-fails" && "$PWD" == */run-* ]]; then exit 5; fi
mkdir -p "$UV_PROJECT_ENVIRONMENT/bin"
cat > "$UV_PROJECT_ENVIRONMENT/bin/python" <<'PYTHON'
#!/usr/bin/env bash
printf 'tests ran in %s\n' "$PWD"
printf 'tests ran with %s\n' "$0"
printf 'tests received %s\n' "$@"
env
ls
PYTHON
chmod +x "$UV_PROJECT_ENVIRONMENT/bin/python"
[[ "$uvCommand" == run ]] || exit 0
shift
exec "$UV_PROJECT_ENVIRONMENT/bin/python" "$@"
STUB

runFromCheckout() {
  printf '%s\n' "$2" > "$sandbox/flox-status"
  rm -f -- "$sandbox/box-deadline" "$sandbox/installs"
  (
    cd -- "$sandbox/$1"
    env HOME="$sandbox" PATH="$stubBin:$PATH" CODER_WORKSPACE_NAME="${3-devbox-fixture}" \
      DEVBOX_SSH_DEADLINE_SECONDS=77 \
      ANTHROPIC_API_KEY=fake-anthropic-value CODER_AGENT_TOKEN=fake-coder-value \
      ADDED_TO_THE_BOX_LATER=fake-unlisted-value \
      "$BASH" "$repoRoot/profiles/work/devbox/run-tests.sh" some/test.py 2>&1
  )
}

passingStatus=0
passingOutput="$(runFromCheckout first-worktree 0)" || passingStatus=$?
check "a passing run exits 0" test "$passingStatus" -eq 0
check "a run uses a folder of its own" outputHas "$passingOutput" "tests ran in $runsDirectory/run-"
check "a run holds the checkout's untracked file" outputHas "$passingOutput" untracked.txt
check "a run hands pytest its arguments" outputHas "$passingOutput" "tests received some/test.py"
mainEnvironment="$sandbox/posthog/.flox/cache/venv"
testEnvironment="$runsDirectory/venv"
mainInstalls="$(grep -F "$mainEnvironment from " "$sandbox/installs")"
check "the main checkout's environment installs only from the main checkout" \
  test "$mainInstalls" = "$mainEnvironment from $sandbox/posthog"
check "the tests' environment installs from the run folder" \
  grep -qF "$testEnvironment from $runsDirectory/run-" "$sandbox/installs"
check "tests run with their own environment's python" outputHas "$passingOutput" "tests ran with $testEnvironment/bin/python"
check "the tests' environment outlives the run" test -x "$testEnvironment/bin/python"
check "a finished run leaves no run folder" test -z "$(find "$runsDirectory" -name 'run-*')"
check "the build receives no variable the script does not name" outputLacks "$passingOutput" fake-
check "tests get the tested tree's example settings" outputHas "$passingOutput" "EXAMPLE_SETTING=from the tested tree"
check "the build keeps its home folder" outputHas "$passingOutput" "HOME=$sandbox"
check "commits made by tests stay unsigned" outputHas "$passingOutput" GIT_CONFIG_KEY_0=commit.gpgsign

check "a run on the box ends at the deadline" grep -qx 77 "$sandbox/box-deadline"

macStatus=0
macOutput="$(runFromCheckout first-worktree 0 "")" || macStatus=$?
check "a run from the Mac exits 0" test "$macStatus" -eq 0
check "a run from the Mac holds the checkout's untracked file" outputHas "$macOutput" untracked.txt
check "a run from the Mac hands the build no credential" outputLacks "$macOutput" fake-
check "a run from the Mac ends on the box at the deadline too" grep -qx 77 "$sandbox/box-deadline"

failingStatus=0
failingOutput="$(runFromCheckout first-worktree 7)" || failingStatus=$?
check "a failed activation keeps its exit status" test "$failingStatus" -eq 7
check "a failed activation that prints its environment shows no credential" outputLacks "$failingOutput" fake-

touch "$sandbox/install-fails"
installStatus=0
runFromCheckout first-worktree 0 > /dev/null || installStatus=$?
rm -- "$sandbox/install-fails"
check "a failed install keeps its exit status" test "$installStatus" -eq 5

realGit="$(command -v git)"
realRemove="$(command -v rm)"
writeProgram git <<STUB
#!/usr/bin/env bash
if [[ " \$* " == *' worktree add '* ]]; then touch "\$HOME/other-pytest"; fi
exec "$realGit" "\$@"
STUB
overlapOutput="$(runFromCheckout first-worktree 0)"
"$realRemove" -- "$stubBin/git"
check "a pytest run that starts during the checkout is waited for" outputLacks "$overlapOutput" "two pytest runs at once"

writeProgram rm <<STUB
#!/usr/bin/env bash
if [[ -e "\$HOME/flox-started" ]]; then sleep 1; fi
exec "$realRemove" "\$@"
STUB
touch "$sandbox/deadline-passes"
deadlineStatus=0
runFromCheckout first-worktree 0 > /dev/null || deadlineStatus=$?
"$realRemove" -- "$stubBin/rm" "$sandbox/deadline-passes" "$sandbox/flox-started"
check "a run past the deadline fails" test "$deadlineStatus" -ne 0
check "a run past the deadline leaves no run folder" test -z "$(find "$runsDirectory" -name 'run-*')"

git -C "$sandbox/posthog" worktree add --quiet --detach "$killedRunFolder"
printf 'left by a killed run\n' > "$killedRunFolder/leftover.txt"
mkdir -p "$runsDirectory/run-half-removed" "$runsDirectory/posthog-made-by-hand"
git -C "$sandbox/posthog" worktree add --quiet --detach "$sandbox/unsaved-work"
printf 'unsaved\n' > "$sandbox/unsaved-work/unsaved.txt"
ln -s "$sandbox/unsaved-work" "$runsDirectory/run-link"
mkdir "$killedRunFolder/read-only"
touch "$killedRunFolder/read-only/file.txt"
chmod 555 "$killedRunFolder/read-only"
leftoverStatus=0
runFromCheckout second-worktree 0 > /dev/null || leftoverStatus=$?
check "leftovers of killed runs do not block a run from another checkout" test "$leftoverStatus" -eq 0
check "the next run clears every leftover run folder" test -z "$(find "$runsDirectory" -name 'run-*')"
check "a link among the run folders never costs the work it points to" test -f "$sandbox/unsaved-work/unsaved.txt"
check "a folder the script did not name stays" test -d "$runsDirectory/posthog-made-by-hand"
git -C "$sandbox/posthog" worktree remove --force "$sandbox/unsaved-work"
check "git forgets every finished run" test "$(git -C "$sandbox/posthog" worktree list | wc -l)" -eq 1

reportTopicResults "devbox run-tests"
