#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { WITHOUT_FILE_WATCH_COMMAND } from "./check-finding-scope.mjs";
import { allow, blockStop, isAttendedMainLoopCall, nearestExistingDirectory, RAW_COMMIT_DENIAL_OPENING, readPayload } from "./hook-io.mjs";
import { isSkillRun, sessionEvents } from "./session-transcript.mjs";

const EDIT_TOOLS = new Set(["Edit", "Write", "MultiEdit"]);
const MAX_LISTED_PATHS = 5;
const FRAMED_BACKGROUND_TOOLS = new Set(["Agent", "Workflow"]);
const BACKGROUND_LAUNCH_FRAMING = /^\s*(?:Async agent launched|Workflow launched in background)/;
const COMMIT_PREFLIGHT_COMMAND = /^\s*(?:cd\s+\S+\s*(?:&&|;)\s*)?node\s+["']?[^\s"']*\/\.claude\/skills\/landing\/preflight\.ts["']?(?:\s|$)/;

function isCommitPreflightCall(event) {
  return event.kind === "toolUse" && event.name === "Bash" && COMMIT_PREFLIGHT_COMMAND.test(String(event.input.command || ""));
}

const RAW_COMMIT_DENIAL = new RegExp(String.raw`\bhook\b[^\n]{0,40}?: ${RAW_COMMIT_DENIAL_OPENING.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`);

const SELF_RUN_MARKER = "commands you can run yourself";
const TRANSCRIPT_FEEDBACK_AGENTS = new Set(["claude", "agy"]);

const SHELL_FENCE = /^[ \t]*```([\w-]*)[^\n`]*\n([\s\S]*?)^[ \t]*```/gm;
const SHELL_FENCE_LANGUAGES = new Set(["", "sh", "bash", "shell", "zsh", "console"]);
const BANG_COMMAND = /(?:^|\n)[ \t]*(?:[-*][ \t]+|\d+\.[ \t]+)?`?![ \t]+([^`\n]+)`?|`![ \t]+([^`\n]+)`/g;
const ADDRESSED_TO_CARBON_UNIT = /\byou(?:'ll)?\s+(?:can\s+|could\s+|need\s+to\s+|should\s+|must\s+|will\s+need\s+to\s+)?(?:run|paste|execute|type|enter)\b|\bin\s+your\s+(?:own\s+)?(?:terminal|shell)\b|\b(?:run|paste|execute)\s+(?:this|these|it|them)\s+yourself\b|(?:^|\n)[ \t]*(?:run|paste|execute)\b[^\n]*:\s*$/i;
const INTERACTIVE_PROGRAM = /^(?:sudo|doas|su|passwd|chsh|ssh-keygen|ssh-add|ssh-copy-id|kinit)\b|^gpg\s+--(?:full-)?gen(?:erate)?-key\b|^tailscale\s+up\b|^aws\s+configure\b|^open\s+https?:/;
const INTERACTIVE_SUBCOMMAND = /(?:^|\s)(?:auth|login|signin|sign-in|adduser|setup-token)\b|^op\s+account\s+add\b/;
const CARBON_UNIT_DECISION = /\brm\s+-\w*[rf]|\bgit\s+(?:push|reset\s+--hard|clean\s+-\w*f|branch\s+-D|filter-(?:branch|repo))\b|--force\b|\b(?:drop\s+(?:table|database)|truncate\s+table)\b|\b(?:npm|pnpm|yarn|cargo|gem)\s+publish\b|\bgh\s+(?:release|pr\s+merge|repo\s+delete)\b|\b(?:kubectl\s+delete|terraform\s+(?:apply|destroy)|helm\s+uninstall)\b|\bdeploy\b/i;
const SCRIPT_RUN = /^(?:(?:ba|z)?sh\s+)?"?((?:~|\$HOME|\/)[^\s"]*)"?(?:\s.*)?$/;
const COMMAND_PREFIX = /^(?:(?:[A-Za-z_]\w*=\S*|env|nohup|command|time|npx|bunx|pnpm\s+dlx|yarn(?:\s+npm)?|pnpm|exec)\s+)+/;
const HANDING_VERB_BEFORE_SPAN = /\b(?:run|type|paste|execute|enter)\s*$/i;
const COMMAND_SEPARATOR = /\s*(?:&&|\|\||;|\|)\s*/;

const EMPTY_STOP_STATE = { editedPaths: new Set(), hasPendingBackground: false, replyText: null, stopFeedbackTexts: [] };

async function readStopState(transcriptPath, agent, worktreeRoot) {
  const editedPaths = new Set();
  let isCommitDeniedThisTurn = false;
  const pendingPreflightIds = new Set();
  const backgroundBashToolUseIds = new Set();
  const framedBackgroundToolUseIds = new Set();
  const pendingBackgroundToolUseIds = new Set();
  let replyText = null;
  let stopFeedbackTexts = [];
  for await (const event of sessionEvents(transcriptPath, agent)) {
    if (event.kind === "prompt") {
      replyText = null;
      stopFeedbackTexts = [];
      isCommitDeniedThisTurn = false;
    }
    if (event.kind === "reply") replyText = event.text;
    if (event.kind === "stopFeedback") stopFeedbackTexts.push(event.text);
    if (isCommitPreflightCall(event)) pendingPreflightIds.add(event.id);
    const isPreflightResult = event.kind === "toolResult" && pendingPreflightIds.delete(event.toolUseId);
    if (event.kind === "toolResult" && RAW_COMMIT_DENIAL.test(event.text)) isCommitDeniedThisTurn = true;
    if (isSkillRun(event, "landing") || (isPreflightResult && !event.isError)) {
      editedPaths.clear();
      isCommitDeniedThisTurn = false;
    }
    const isToolUse = event.kind === "toolUse";
    if (isToolUse && event.name === "Bash" && event.input.run_in_background === true) backgroundBashToolUseIds.add(event.id);
    if (isToolUse && FRAMED_BACKGROUND_TOOLS.has(event.name)) framedBackgroundToolUseIds.add(event.id);
    if (isBackgroundLaunchResult(event, backgroundBashToolUseIds, framedBackgroundToolUseIds)) pendingBackgroundToolUseIds.add(event.toolUseId);
    if (event.kind === "taskNotification") pendingBackgroundToolUseIds.delete(event.toolUseId);
    if (!isToolUse || !EDIT_TOOLS.has(event.name)) continue;
    const filePath = String(event.input.file_path || "");
    if (path.isAbsolute(filePath)) editedPaths.add(filePath);
  }
  if (isCommitDeniedThisTurn && worktreeRoot) editedPaths.add(worktreeRoot);
  return { editedPaths, hasPendingBackground: pendingBackgroundToolUseIds.size > 0, replyText, stopFeedbackTexts };
}

function isBackgroundLaunchResult(event, backgroundBashToolUseIds, framedBackgroundToolUseIds) {
  if (event.kind !== "toolResult" || event.isError) return false;
  if (backgroundBashToolUseIds.has(event.toolUseId)) return true;
  return framedBackgroundToolUseIds.has(event.toolUseId) && BACKGROUND_LAUNCH_FRAMING.test(event.text);
}

function runGit(directory, args) {
  return spawnSync("git", [...WITHOUT_FILE_WATCH_COMMAND, "-C", directory, ...args], {
    encoding: "utf8",
    timeout: 3000,
    killSignal: "SIGKILL",
    stdio: ["ignore", "pipe", "ignore"],
  });
}

function worktreeRootOf(workingDirectory) {
  if (typeof workingDirectory !== "string" || !workingDirectory) return "";
  const toplevelProbe = runGit(path.resolve(workingDirectory), ["rev-parse", "--show-toplevel"]);
  return toplevelProbe.status === 0 ? toplevelProbe.stdout.trim() : "";
}

function groupPathsByWorktree(editedPaths) {
  const claudeDirectory = path.join(os.homedir(), ".claude") + path.sep;
  const pathsByWorktree = new Map();
  for (const filePath of editedPaths) {
    if (filePath.startsWith(claudeDirectory)) continue;
    const probeDirectory = fs.statSync(filePath, { throwIfNoEntry: false })?.isDirectory() ? filePath : nearestExistingDirectory(filePath);
    const toplevelProbe = runGit(probeDirectory, ["rev-parse", "--show-toplevel"]);
    const worktree = toplevelProbe.status === 0 ? toplevelProbe.stdout.trim() : "";
    if (!worktree) continue;
    pathsByWorktree.set(worktree, [...(pathsByWorktree.get(worktree) ?? []), filePath]);
  }
  return pathsByWorktree;
}

function uncommittedPaths(pathsByWorktree) {
  const dirtyPaths = [];
  for (const [worktree, filePaths] of pathsByWorktree) {
    const statusProbe = runGit(worktree, ["status", "--porcelain", "--untracked-files=all", "--", ...filePaths]);
    if (statusProbe.status !== 0) continue;
    for (const statusLine of statusProbe.stdout.split("\n")) {
      if (statusLine.trim()) dirtyPaths.push(path.join(worktree, statusLine.slice(3)));
    }
  }
  return dirtyPaths;
}

function uncommittedReason(payload, stopState) {
  if (payload.stop_hook_active === true || !isAttendedMainLoopCall(payload)) return "";
  if (stopState.editedPaths.size === 0) return "";
  const dirtyPaths = uncommittedPaths(groupPathsByWorktree(stopState.editedPaths));
  if (dirtyPaths.length === 0) return "";
  const hasPendingBackground = (payload.agent === "claude" && stopState.hasPendingBackground)
    || (payload.agent === "agy" && payload.fullyIdle === false);
  if (hasPendingBackground) return "";
  const listedPaths = dirtyPaths.slice(0, MAX_LISTED_PATHS).join(", ");
  const unlistedCount = dirtyPaths.length - MAX_LISTED_PATHS;
  const moreSuffix = unlistedCount > 0 ? ` and ${unlistedCount} more` : "";
  return `This turn ends with uncommitted edits this session made and no /landing since: ${listedPaths}${moreSuffix}. ` +
    "Run the review gate (the intent's gate, else /gating-reviews), then /landing, now. If <land_when_done> exempts this turn (the carbon unit said not to commit, " +
    "the work was exploration, or it is one slice of a plan still in flight), say which in one line and stop again.";
}

function handedCommandReason(payload, stopState, canReadTranscript) {
  if (payload.agent_id) return "";
  const replyText = typeof payload.last_assistant_message === "string" || !canReadTranscript ? payload.last_assistant_message : stopState.replyText;
  if (typeof replyText !== "string") return "";
  const hasSentBack = TRANSCRIPT_FEEDBACK_AGENTS.has(payload.agent) && canReadTranscript
    ? stopState.stopFeedbackTexts.some((feedbackText) => feedbackText.includes(SELF_RUN_MARKER))
    : payload.stop_hook_active === true;
  if (hasSentBack) return "";
  return selfRunReason(replyText, typeof payload.cwd === "string" ? payload.cwd : "");
}

function paragraphAround(replyText, index) {
  const paragraphStart = replyText.lastIndexOf("\n\n", index);
  const paragraphEnd = replyText.indexOf("\n\n", index);
  return replyText.slice(paragraphStart + 1, paragraphEnd === -1 ? undefined : paragraphEnd);
}

function isInlineSpanHandedOver(replyText, match) {
  const textBeforeSpan = replyText.slice(Math.max(0, match.index - 40), match.index);
  return HANDING_VERB_BEFORE_SPAN.test(textBeforeSpan) || ADDRESSED_TO_CARBON_UNIT.test(paragraphAround(replyText, match.index));
}

function bangCommandsOf(replyText) {
  return [...replyText.matchAll(BANG_COMMAND)]
    .filter((match) => match[1] !== undefined || isInlineSpanHandedOver(replyText, match))
    .map((match) => (match[1] ?? match[2]).trim())
    .filter(Boolean);
}

function addressedFenceCommandsOf(replyText) {
  const commands = [];
  for (const fence of replyText.matchAll(SHELL_FENCE)) {
    if (!SHELL_FENCE_LANGUAGES.has(fence[1].toLowerCase())) continue;
    const precedingParagraph = replyText.slice(Math.max(0, fence.index - 300), fence.index).split(/\n[ \t]*\n/).filter((paragraph) => paragraph.trim()).at(-1) ?? "";
    if (!ADDRESSED_TO_CARBON_UNIT.test(precedingParagraph)) continue;
    const fenceCommand = fence[2].replace(/\\\n/g, " ").split("\n")
      .map((line) => line.trim().replace(/^(?:\$|!)\s+/, ""))
      .filter((line) => line && !line.startsWith("#"))
      .join(" && ");
    if (fenceCommand) commands.push(fenceCommand);
  }
  return commands;
}

function isScriptOutsideSession(bareCommand, sessionDirectory) {
  const scriptPath = bareCommand.match(SCRIPT_RUN)?.[1];
  if (!scriptPath) return false;
  if (!sessionDirectory || !path.relative(sessionDirectory, os.homedir()).startsWith("..")) return true;
  const absoluteScriptPath = scriptPath.replace(/^(?:~|\$HOME)(?=\/|$)/, os.homedir());
  const relativeToSession = path.relative(sessionDirectory, absoluteScriptPath);
  return relativeToSession.startsWith("..") || path.isAbsolute(relativeToSession);
}

function needsCarbonUnit(command, sessionDirectory) {
  if (CARBON_UNIT_DECISION.test(command)) return true;
  return command.split(COMMAND_SEPARATOR).some((segment) => {
    const bareCommand = segment.replace(COMMAND_PREFIX, "");
    return INTERACTIVE_PROGRAM.test(bareCommand) || INTERACTIVE_SUBCOMMAND.test(bareCommand) || isScriptOutsideSession(bareCommand, sessionDirectory);
  });
}

function selfRunReason(replyText, sessionDirectory) {
  const bangCommands = bangCommandsOf(replyText);
  const handedCommands = [...new Set([...bangCommands, ...addressedFenceCommandsOf(replyText)])];
  const runnableCommands = handedCommands.filter((command) => !needsCarbonUnit(command, sessionDirectory));
  if (runnableCommands.length > 0) {
    return `The reply hands over ${runnableCommands.slice(0, 3).map((command) => `\`${command.slice(0, 80)}\``).join(", ")}, commands you can run yourself. ` +
      "Run them now, in the background when long (run_in_background, or agy's WaitMsBeforeAsync of 10 seconds or less), and keep working; " +
      "hand over only steps that need the carbon unit, such as a login, as one script file.";
  }
  if (bangCommands.length < 2) return "";
  return `The reply hands over ${bangCommands.length} \`!\` commands; besides commands you can run yourself, ` +
    "interactive steps ship as one script file the carbon unit runs in their own terminal.";
}

function reasonOrNone(buildReason) {
  try {
    return buildReason();
  } catch {
    return "";
  }
}

async function main() {
  const payload = readPayload();
  if (!payload || typeof payload !== "object") allow();
  const canReadTranscript = typeof payload.transcript_path === "string" && fs.existsSync(payload.transcript_path);
  const stopState = canReadTranscript ? await readStopState(payload.transcript_path, payload.agent, worktreeRootOf(payload.cwd)) : EMPTY_STOP_STATE;
  const reasons = [reasonOrNone(() => uncommittedReason(payload, stopState)), reasonOrNone(() => handedCommandReason(payload, stopState, canReadTranscript))].filter(Boolean);
  if (reasons.length > 0) blockStop(reasons.join("\n\n"));
  allow();
}

try {
  await main();
} catch {
  allow();
}
