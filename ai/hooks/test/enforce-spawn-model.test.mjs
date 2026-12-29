import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { runHook } from "./harness.mjs";

test("spawn prompt missing scope markers and a model is denied once for both, with the missing lines prefilled from the prompt", () => {
  const processResult = runHook("enforce-spawn-model.mjs", {
    tool_name: "Agent",
    tool_input: { prompt: "Scope:\nai/hooks" },
  });

  assert.equal(processResult.status, 0);
  const output = JSON.parse(processResult.stdout);
  assert.equal(output.hookSpecificOutput.permissionDecision, "deny");
  assert.match(output.hookSpecificOutput.permissionDecisionReason, /Out of scope:/);
  assert.match(output.hookSpecificOutput.permissionDecisionReason, /Definition of done:/);
  assert.match(
    output.hookSpecificOutput.permissionDecisionReason,
    /\nOut of scope: <fill in>\nDefinition of done: <fill in>/,
  );
  assert.match(output.hookSpecificOutput.permissionDecisionReason, /explicit model pin/);
  const unscopedProcess = runHook("enforce-spawn-model.mjs", { tool_name: "Agent", tool_input: { prompt: "\nFix the parser in ai/hooks.\nThen report." } });
  assert.match(JSON.parse(unscopedProcess.stdout).hookSpecificOutput.permissionDecisionReason, /\nScope: Fix the parser in ai\/hooks\.\nOut of scope: <fill in>\nDefinition of done: <fill in>/);
});

test("fork and web-fetch spawns without scope markers or a model are allowed", () => {
  for (const subagentType of ["fork", "web-fetch"]) {
    const processResult = runHook("enforce-spawn-model.mjs", {
      tool_name: "Agent",
      agent: "claude",
      tool_input: { subagent_type: subagentType, prompt: "Read https://example.com and answer." },
    });

    assert.equal(processResult.status, 0);
    assert.equal(processResult.stdout, "");
  }
});

test("spawn prompt with every scope marker is allowed", () => {
  const processResult = runHook("enforce-spawn-model.mjs", {
    tool_name: "Task",
    tool_input: {
      model: "opus",
      prompt: "## scope:\nai/hooks\n### OUT OF SCOPE:\nai/agents\nDefinition of done:\nTests pass.",
    },
  });

  assert.equal(processResult.status, 0);
  assert.equal(processResult.stdout, "");
});

test("spawn prompt with scope markers still requires a model", () => {
  const processResult = runHook("enforce-spawn-model.mjs", {
    tool_name: "Agent",
    tool_input: {
      prompt: "Scope:\nai/hooks\nOut of scope:\nai/agents\nDefinition of done:\nTests pass.",
    },
  });

  assert.equal(processResult.status, 0);
  const output = JSON.parse(processResult.stdout);
  assert.equal(output.hookSpecificOutput.permissionDecision, "deny");
  assert.match(output.hookSpecificOutput.permissionDecisionReason, /explicit model pin/);
});

test("an agy invoke_subagent is held to the scope markers but not to a model pin", () => {
  const agySpawn = (prompt) => runHook("enforce-spawn-model.mjs", {
    hookEventName: "PreToolUse",
    conversationId: "agy-conversation",
    toolCall: { name: "invoke_subagent", args: { Prompt: prompt, Role: "Lister", TypeName: "self" } },
  }, {}, process.cwd(), ["--agent=agy"]);
  const deniedProcess = agySpawn("Run ls.");
  const decision = JSON.parse(deniedProcess.stdout);
  assert.equal(decision.decision, "deny");
  assert.match(decision.reason, /missing required scope markers/);
  const allowedProcess = agySpawn("Scope:\nls\nOut of scope:\nedits\nDefinition of done:\nnames listed.");
  assert.equal(allowedProcess.stdout, "");
});

test("a Codex spawn_agent carrying its task in items is held to the scope markers", () => {
  const hookProcess = runHook("enforce-spawn-model.mjs", {
    tool_name: "spawn_agent",
    tool_input: { items: [{ type: "text", text: "Run ls." }] },
  }, {}, process.cwd(), ["--agent=codex"]);
  assert.match(JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecisionReason, /missing required scope markers/);
});

test("a Glimmervoid child prompt, through the session tool or the CLI, naming a skill with a child template needs that skill run first", () => {
  const transcriptDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "spawn-skill-"));
  const writeTranscript = (fileName, entries) => {
    const transcriptPath = path.join(transcriptDirectory, fileName);
    fs.writeFileSync(transcriptPath, entries.map((entry) => JSON.stringify(entry)).join("\n") + "\n");
    return transcriptPath;
  };
  const userPrompt = { type: "user", message: { role: "user", content: "shepherd these" } };
  const shepherdingRun = [
    { type: "assistant", message: { role: "assistant", content: [{ type: "tool_use", id: "tool-Skill", name: "Skill", input: { skill: "shepherding-prs" } }] } },
    { type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "tool-Skill", content: "Launching skill: shepherding-prs" }] } },
  ];
  const skippedSkill = writeTranscript("skipped.jsonl", [userPrompt]);
  const ranSkill = writeTranscript("ran.jsonl", [userPrompt, ...shepherdingRun]);
  const sessionCall = (transcriptPath, toolInput) => runHook("enforce-spawn-model.mjs", {
    tool_name: "mcp__glimmervoid__session",
    transcript_path: transcriptPath,
    tool_input: toolInput,
  });

  const deniedSpawn = sessionCall(skippedSkill, { action: "spawn", prompt: "Run /shepherding-prs as the child for PostHog/posthog#1." });
  assert.equal(JSON.parse(deniedSpawn.stdout).hookSpecificOutput.permissionDecision, "deny");
  assert.match(JSON.parse(deniedSpawn.stdout).hookSpecificOutput.permissionDecisionReason, /Run \/shepherding-prs first/);
  const deniedSend = sessionCall(skippedSkill, { action: "send", child: "c1", text: "Keep going with /shepherding-prs." });
  assert.equal(JSON.parse(deniedSend.stdout).hookSpecificOutput.permissionDecision, "deny");
  assert.equal(sessionCall(ranSkill, { action: "spawn", prompt: "Run /shepherding-prs as the child for PostHog/posthog#1." }).stdout, "");
  assert.equal(sessionCall(skippedSkill, { action: "spawn", prompt: "Hand this to /specifying in /tmp/shepherding-prs." }).stdout, "");
  for (const bypass of [
    { action: "spawn", prompt: "Shepherd PostHog/posthog#1.", done: ["Run /shepherding-prs as the child :: true"] },
    { action: "spawn", prompt: "Use the shepherding-prs skill as the child for PostHog/posthog#1." },
    { action: "spawn", prompt: "Run /Shepherding-PRs as the child for PostHog/posthog#1." },
    { action: "spawn", operatorMessages: ["latest"], refs: ["skill:shepherding-prs"] },
    { action: "send", child: "c1", refs: ["skill:shepherding-prs"] },
  ]) assert.equal(JSON.parse(sessionCall(skippedSkill, bypass).stdout).hookSpecificOutput.permissionDecision, "deny");
  assert.equal(sessionCall(ranSkill, { action: "spawn", operatorMessages: ["latest"], refs: ["skill:shepherding-prs"] }).stdout, "");
  assert.equal(sessionCall(skippedSkill, { action: "spawn", operatorMessages: ["latest"], refs: ["ai/MODELS.md"] }).stdout, "");
  const cliSpawn = (transcriptPath) => runHook("guard-workflow.mjs", {
    tool_name: "Bash",
    transcript_path: transcriptPath,
    tool_input: { command: 'glimmervoid spawn "Run /shepherding-prs as the child for PostHog/posthog#1."' },
  });
  assert.equal(JSON.parse(cliSpawn(skippedSkill).stdout).hookSpecificOutput.permissionDecision, "deny");
  assert.equal(cliSpawn(ranSkill).stdout, "");
  const promptFile = path.join(transcriptDirectory, "child-prompt.txt");
  fs.writeFileSync(promptFile, "Run /shepherding-prs as the child for PostHog/posthog#1.");
  const fileSpawn = runHook("guard-workflow.mjs", {
    tool_name: "Bash",
    transcript_path: skippedSkill,
    tool_input: { command: `glimmervoid spawn "$(cat ${promptFile})"` },
  });
  assert.equal(JSON.parse(fileSpawn.stdout).hookSpecificOutput.permissionDecision, "deny");
  const agySessionSpawn = runHook("enforce-spawn-model.mjs", {
    hookEventName: "PreToolUse",
    conversationId: "agy-conv",
    transcriptPath: writeTranscript("agy-skipped.jsonl", [{ step_index: 0, type: "USER_INPUT", content: "<USER_REQUEST>\nshepherd these\n</USER_REQUEST>" }]),
    toolCall: {
      name: "call_mcp_tool",
      args: { ServerName: "glimmervoid_glimmervoid", ToolName: "session", Arguments: { action: "spawn", prompt: "Run /shepherding-prs as the child for PostHog/posthog#1." } },
    },
  }, {}, process.cwd(), ["--agent=agy"]);
  assert.equal(JSON.parse(agySessionSpawn.stdout).decision, "deny");
  fs.rmSync(transcriptDirectory, { recursive: true, force: true });
});
