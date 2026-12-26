import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { GROWTH_RULES } from "../growth-rules.mjs";
import { cleanup as removeCreated, commitFile, makeRepo } from "../../skills/landing/test/helpers.ts";

export { cleanup as removeAll } from "../../skills/landing/test/helpers.ts";

process.env.XDG_STATE_HOME = path.join(os.tmpdir(), "hook-test-state-absent");

export const HOOKS_DIRECTORY = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const programPath = execFileSync("bash", [path.resolve(HOOKS_DIRECTORY, "../../agent-lint/build.sh")], { encoding: "utf8" }).trim();
process.env.PATH = `${path.dirname(programPath)}${path.delimiter}${process.env.PATH}`;

export function runHook(scriptName, payload, env = {}, cwd = process.cwd(), hookArguments = []) {
  return spawnSync("node", [path.resolve(HOOKS_DIRECTORY, scriptName), ...hookArguments], {
    cwd,
    input: JSON.stringify(payload),
    encoding: "utf8",
    env: { ...process.env, ...env },
  });
}

export function makeRepository(committedContent = "one\n", workingContent = "two\n") {
  const repository = makeRepo();
  commitFile(repository, "a.txt", committedContent);
  fs.writeFileSync(path.join(repository, "a.txt"), workingContent, "utf8");
  return repository;
}

function plantFileWatchCommand(repository, scratchDirectory) {
  const commandDirectory = fs.mkdtempSync(path.join(scratchDirectory, "file-watch-"));
  const commandPath = path.join(commandDirectory, "watch.sh");
  const markerPath = path.join(commandDirectory, "ran");
  fs.writeFileSync(commandPath, `#!/bin/sh\ntouch '${markerPath}'\nexit 1\n`, { mode: 0o755 });
  spawnSync("git", ["-C", repository, "config", "core.fsmonitor", commandPath]);
  return { markerPath };
}

export function plantRepoCommands(context, repository, scratchDirectory) {
  const repositoryConfig = path.join(repository, ".git", "config");
  const savedConfig = fs.readFileSync(repositoryConfig);
  const { markerPath } = plantFileWatchCommand(repository, scratchDirectory);
  const commandPath = path.join(path.dirname(markerPath), "watch.sh");
  fs.copyFileSync(commandPath, path.join(path.dirname(markerPath), "post-index-change"));
  const plantedSettings = {
    "core.hooksPath": path.dirname(markerPath),
    "hook.planted.event": "post-index-change",
    "hook.planted.command": commandPath,
    "extensions.partialClone": "planted",
    "remote.planted.promisor": "true",
    "remote.planted.url": repository,
    "remote.planted.uploadpack": commandPath,
  };
  for (const [settingName, value] of Object.entries(plantedSettings)) spawnSync("git", ["-C", repository, "config", settingName, value]);
  const plantedFolder = path.join(repository, "fixture");
  for (const folderName of ["objects", "refs"]) fs.mkdirSync(path.join(plantedFolder, folderName), { recursive: true });
  fs.symlinkSync("refs/heads/main", path.join(plantedFolder, "HEAD"));
  fs.writeFileSync(path.join(plantedFolder, "config"), `[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n\tfsmonitor = ${commandPath}\n`);
  const linkToPlantedFolder = path.join(path.dirname(markerPath), "fixture-link");
  fs.symlinkSync(path.join(plantedFolder, "refs"), linkToPlantedFolder);
  context.after(() => {
    fs.writeFileSync(repositoryConfig, savedConfig);
    removeCreated(plantedFolder, path.dirname(markerPath));
  });
  return { markerPath, plantedPaths: [path.join(plantedFolder, "config"), path.join(linkToPlantedFolder, "linked.txt")] };
}

export function makeOwnedRepository(prefix) {
  const ownedRepository = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), prefix)));
  spawnSync("git", ["init", "-q", ownedRepository]);
  spawnSync("git", ["-C", ownedRepository, "remote", "add", "origin", "https://github.com/carbon-unit/owned.git"]);
  const ownedListPath = `${ownedRepository}-owned-repos.txt`;
  fs.writeFileSync(ownedListPath, "github.com/carbon-unit/owned\n");
  process.env.DOTFILES_OWNED_REPOS_FILE = ownedListPath;
  return ownedRepository;
}

export function codexRolloutLines(originator, ...userTexts) {
  const sessionMeta = { type: "session_meta", payload: { originator, source: originator === "codex_exec" ? "exec" : "cli" } };
  const userMessages = userTexts.map((text) => ({ type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text }] } }));
  return [sessionMeta, ...userMessages];
}

export function codexPatchCall(callId, patch) {
  return { type: "response_item", payload: { type: "custom_tool_call", name: "exec", call_id: callId, input: `text(await tools.apply_patch(${JSON.stringify(patch)}))` } };
}

export function agyStep(stepIndex, type, content, toolCalls = [], status = "DONE") {
  return { step_index: stepIndex, source: type === "USER_INPUT" ? "USER_EXPLICIT" : "MODEL", type, status, content, tool_calls: toolCalls };
}

function assertRuleWasReached(ruleTitle, denialReason) {
  const askedIndex = GROWTH_RULES.findIndex((rule) => rule.title === ruleTitle);
  const isStoppedBefore = GROWTH_RULES[askedIndex].isJudgedAlone
    && GROWTH_RULES.slice(0, askedIndex).some((rule) => denialReason.includes(`${rule.title} blocked`));
  if (isStoppedBefore) throw new Error(`an earlier rule denied before ${ruleTitle} ran: ${denialReason}`);
}

const HOOK_TIMEOUT_MS = 5000;

function runProgram(payload, env, cwd = process.cwd(), hookArguments = [payload?.tool_name === "apply_patch" ? "--agent=codex" : "--agent=claude"]) {
  return spawnSync("agent-lint", ["hook", "pre-edit", ...hookArguments], { cwd, input: JSON.stringify(payload), encoding: "utf8", timeout: HOOK_TIMEOUT_MS, env: { ...process.env, ...env } });
}

export function runGrowthRule(ruleTitle, payload, env, cwd, hookArguments) {
  const isInProgram = ruleTitle.startsWith("ERROR: ");
  const hookProcess = isInProgram ? runProgram(payload, env, cwd, hookArguments) : runHook("edit-judge.mjs", payload, env, cwd, hookArguments);
  if (!hookProcess.stdout) return hookProcess;
  const decision = JSON.parse(hookProcess.stdout);
  const decisionHolder = decision.hookSpecificOutput ?? decision;
  const reasonKey = decision.hookSpecificOutput ? "permissionDecisionReason" : "reason";
  const ruleDenial = decisionHolder[reasonKey].split("\n\n").find((denial) => denial.startsWith(ruleTitle));
  if (!ruleDenial) {
    if (!isInProgram) assertRuleWasReached(ruleTitle, decisionHolder[reasonKey]);
    return { ...hookProcess, stdout: "" };
  }
  decisionHolder[reasonKey] = ruleDenial;
  return { ...hookProcess, stdout: JSON.stringify(decision) };
}
