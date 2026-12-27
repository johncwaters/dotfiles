#!/usr/bin/env bash

set -euo pipefail

topicDir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
repoRoot="$(cd -- "$topicDir/.." && pwd)"
source "$repoRoot/test/harness.sh"

for skillWithDependenciesDirectory in "$topicDir/skills/animating" "$topicDir/skills/auditing-brand" "$topicDir/skills/designing-ui" "$topicDir/skills/writing-in-voice"; do
  if [[ ! -d "$skillWithDependenciesDirectory/node_modules" ]]; then
    (cd -- "$skillWithDependenciesDirectory" && npm ci --omit=dev --ignore-scripts --no-audit --no-fund > /dev/null)
  fi
done

lintProgram="$(bash "$repoRoot/agent-lint/build.sh")"
lintProgramDirectory="$(dirname -- "$lintProgram")"
AGENT_LINT_BUILDS="$(dirname -- "$lintProgramDirectory")"
export AGENT_LINT_BUILDS PATH="$lintProgramDirectory:$PATH"
startSandboxHome "ai-behavior"
export XDG_STATE_HOME="$sandbox/.local/state"

shopt -s nullglob
hookTestFiles=("$topicDir"/hooks/test/*.test.mjs "$repoRoot"/profiles/work/hooks/test/*.test.mjs)
workflowTestFiles=("$topicDir"/workflows/test/*.test.mjs)
commitTestFiles=("$topicDir"/skills/landing/test/*.test.ts)
retroTestFiles=("$topicDir"/skills/running-retros/test/*.test.ts)
releaseTestFiles=("$topicDir"/skills/releasing/test/*.test.ts)
specTestFiles=("$topicDir"/skills/specifying/test/*.test.ts)
capturingUiTestFiles=("$topicDir"/skills/capturing-ui/test/*.test.mjs)
socialImagesTestFiles=("$topicDir"/skills/composing-social-images/test/*.test.mjs)
animatingTestFiles=("$topicDir"/skills/animating/test/*.test.mjs)
hudTestFiles=("$topicDir"/hud/test/*.test.mjs)
whiteboardTestFiles=("$topicDir"/skills/drawing-whiteboards/test/*.test.ts)
shepherdingTestFiles=("$topicDir"/skills/shepherding-prs/test/*.test.ts)
workSkillTestFiles=("$repoRoot"/profiles/work/skills/*/test/*.test.ts)
shopt -u nullglob
maxConcurrentTestFiles="$(node -p 'String(Math.max(1, Math.min(4, os.availableParallelism() - 1)))')"
check "all behavior test groups are present" \
  test "$((${#hookTestFiles[@]} > 0 && ${#workflowTestFiles[@]} > 0 && ${#commitTestFiles[@]} > 0 && ${#retroTestFiles[@]} > 0 && ${#releaseTestFiles[@]} > 0 && ${#specTestFiles[@]} > 0 && ${#capturingUiTestFiles[@]} > 0 && ${#socialImagesTestFiles[@]} > 0 && ${#animatingTestFiles[@]} > 0 && ${#hudTestFiles[@]} > 0 && ${#whiteboardTestFiles[@]} > 0 && ${#shepherdingTestFiles[@]} > 0 && ${#workSkillTestFiles[@]} > 0))" -eq 1
if ((${#hookTestFiles[@]} > 0 && ${#workflowTestFiles[@]} > 0 && ${#commitTestFiles[@]} > 0 && ${#retroTestFiles[@]} > 0 && ${#releaseTestFiles[@]} > 0 && ${#capturingUiTestFiles[@]} > 0 && ${#socialImagesTestFiles[@]} > 0 && ${#animatingTestFiles[@]} > 0 && ${#hudTestFiles[@]} > 0 && ${#whiteboardTestFiles[@]} > 0 && ${#shepherdingTestFiles[@]} > 0)); then
  check "hook, workflow, landing, running-retros, releasing, capturing-ui, composing-social-images, animating, hud, drawing-whiteboards, and shepherding-prs behavior tests pass" node --test --test-concurrency="$maxConcurrentTestFiles" "${hookTestFiles[@]}" "${workflowTestFiles[@]}" "${commitTestFiles[@]}" "${retroTestFiles[@]}" "${releaseTestFiles[@]}" "${capturingUiTestFiles[@]}" "${socialImagesTestFiles[@]}" "${animatingTestFiles[@]}" "${hudTestFiles[@]}" "${whiteboardTestFiles[@]}" "${shepherdingTestFiles[@]}"
fi
check "auditing-brand census tests pass" node --test "$topicDir/skills/auditing-brand/test/census.test.ts"
check "improving-skills keep rule, audit and rollback tests pass" node --test "$topicDir"/skills/improving-skills/test/*.test.ts
check "securing-browser-code check tests pass" node --test "$topicDir/skills/securing-browser-code/test/check.test.ts"
check "diagnosing-machine CLI tests pass" node --test "$topicDir/skills/diagnosing-machine/test/diagnose.test.ts"
check "writing-in-voice draft lint tests pass" node --test "$topicDir/skills/writing-in-voice/test/lint-draft.test.mjs"
check "designing-ui layout shift tests pass" node --test "$topicDir/skills/designing-ui/test/layout-shift.test.mjs"
if ((${#workSkillTestFiles[@]} > 0)); then
  check "work profile skill behavior tests pass" node --test --test-concurrency="$maxConcurrentTestFiles" "${workSkillTestFiles[@]}"
fi

if ((${#specTestFiles[@]} > 0)); then
  check "design spec render and documentation contracts pass" node --test --test-concurrency=1 "${specTestFiles[@]}"
fi

check "every shared and profile skill passes skill-lint" node "$topicDir/hooks/skill-lint.mjs"

workflowPinsEveryAgentCall() {
  local workflowPath="$1"
  local agentCallCount
  local modelPinnedCallCount
  agentCallCount="$(grep -oF 'agent(' "$workflowPath" | wc -l)"
  modelPinnedCallCount="$(grep -Ec "agent\\([^,]+, \\{ model: '[^']+'" "$workflowPath" || true)"
  [[ "$agentCallCount" -eq "$modelPinnedCallCount" ]]
}

workflowCarriesDelegationMarkers() {
  local workflowPath="$1"
  grep -qF 'Scope:' "$workflowPath" \
    && grep -qF 'Out of scope:' "$workflowPath" \
    && grep -qF 'Definition of done:' "$workflowPath"
}

workflowModelIdsComeFromModels() {
  local workflowPath="$1"
  local modelId
  while read -r modelId; do
    [[ -n "$modelId" ]] || continue
    grep -qF -- "$modelId" "$topicDir/MODELS.md" || return 1
  done < <(
    {
      grep -oE 'gpt-[a-z0-9]+([.-][a-z0-9]+)*' "$workflowPath" || true
      grep -oE "model: '[^']+'" "$workflowPath" | sed -E "s/^model: '(.*)'$/\1/" || true
    } | sort -u
  )
}

workflowAvoidsResumeBreakingCalls() {
  ! grep -qE 'Math\.random\(|Date\.now\(|new Date\(\)' "$1"
}

shopt -s nullglob
workflowScripts=("$topicDir"/workflows/*.js)
shopt -u nullglob
check "workflow scripts are present" test "${#workflowScripts[@]}" -gt 0
for workflowPath in "${workflowScripts[@]}"; do
  workflowName="$(basename -- "$workflowPath")"
  check "$workflowName pins every agent model" workflowPinsEveryAgentCall "$workflowPath"
  check "$workflowName carries delegation markers" workflowCarriesDelegationMarkers "$workflowPath"
  check "$workflowName names only models MODELS.md lists" workflowModelIdsComeFromModels "$workflowPath"
  check "$workflowName avoids calls the workflow runtime rejects" workflowAvoidsResumeBreakingCalls "$workflowPath"
done

mainGuardsResolveSymlinks() {
  local unresolvedScripts
  unresolvedScripts="$(
    grep -rlE --include='*.mjs' --include='*.js' --include='*.ts' --exclude-dir=node_modules 'import\.meta\.url.*argv\[1\]|argv\[1\].*import\.meta\.url' "$topicDir" \
      | xargs -r grep -LE 'realpathSync\(process\.argv\[1\]\)'
  )"
  [[ -z "$unresolvedScripts" ]] || { printf 'unresolved main guard: %s\n' $unresolvedScripts >&2; return 1; }
}
check "every script main guard resolves argv[1] through symlinks" mainGuardsResolveSymlinks

reportTopicResults "ai behavior"
