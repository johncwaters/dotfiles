import assert from "node:assert/strict";
import { test } from "node:test";
import { runHook } from "./harness.mjs";

const REMOVAL_PROMPT = {
  hook_event_name: "PermissionRequest",
  permission_mode: "bypassPermissions",
  agent_id: "abf5b83cec21afeef",
  tool_name: "Bash",
  tool_input: { command: 'for c in a b; do rm -f "$OUT/$c"/*; done' },
};

function answerTo(payload) {
  const { status, stdout } = runHook("coach-unsafe-rm.mjs", payload);
  assert.equal(status, 0);
  return stdout === "" ? null : JSON.parse(stdout).hookSpecificOutput;
}

test("a Bash prompt in a bypass-mode subagent, which has no time limit, is refused with the rewrite", () => {
  for (const command of [REMOVAL_PROMPT.tool_input.command, "trap 'rm -f \"$D\"/*' EXIT", 'D=$(pwd); rmdir "${D:?}"', 'eval "$BUILD_STEP"']) {
    const answer = answerTo({ ...REMOVAL_PROMPT, tool_input: { command } });
    assert.equal(answer?.hookEventName, "PermissionRequest", command);
    assert.equal(answer.decision.behavior, "deny", command);
    assert.match(answer.decision.message, /literal paths/, command);
  }
});

test("every other prompt still reaches the carbon unit", () => {
  const mainSessionPrompt = { ...REMOVAL_PROMPT, agent_id: undefined };
  const otherPrompts = [mainSessionPrompt, { ...REMOVAL_PROMPT, permission_mode: "default" }, { ...REMOVAL_PROMPT, tool_name: "Write" }, "not a payload", null];
  for (const prompt of otherPrompts) assert.equal(answerTo(prompt), null, JSON.stringify(prompt));
});
