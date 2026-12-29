import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { protectedPaths } from "../protected-paths.mjs";
import { denyPreToolUse } from "./hook-io.mjs";
import { simpleCommandsIn } from "./shell-commands.mjs";
import { guardPullRequestBodyLength } from "./pr-body.mjs";

const PROTECTED_ENV_BASENAME = /^\.env(?:\..+)?$/i;
const SAFE_ENV_TEMPLATE_SUFFIX = /\.(?:example|sample|template|dist)$/i;
const HOME_REFERENCE = /^(?:~|\$HOME|\$\{HOME\})(?=\/|$)/;
const SHELL_READ_COMMANDS = new Set([
  "cat", "head", "tail", "less", "more", "sed", "awk", "grep", "rg", "egrep", "fgrep",
  "cut", "bat", "nl", "od", "xxd", "strings", "base64", "jq", "source", ".",
]);
const PATTERN_FIRST_COMMANDS = new Set(["sed", "awk", "grep", "rg", "egrep", "fgrep", "jq"]);
const PATTERN_OPTION = /^(?:-[A-Za-z]*[ef]|--(?:regexp|expression|file|from-file)(?:=.*)?)$/;
const SHELL_KEYWORDS = new Set(["if", "then", "elif", "else", "while", "until", "do", "!", "{", "time"]);
const COMMAND_WRAPPER_WORDS = new Set(["command", "env", "exec", "nohup", "sudo", "timeout", "nice", "stdbuf", "xargs"]);
const SHELL_PROGRAMS = new Set(["sh", "bash", "zsh", "dash", "ksh"]);
const GIT_GLOBAL_VALUE_OPTIONS = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--super-prefix", "--config-env"]);
const GH_VALUE_OPTIONS = new Set(["-R", "--repo", "-h", "--hostname", "-u", "--user"]);
const IRREVERSIBLE_GIT_ALIAS = /^(?:-c)?alias\.[^=\s]+=.*\b(?:reset|restore|clean|checkout|switch|stash|push)\b/i;
const STASH_ACTIONS_LOSING_WORK = new Set(["save", "push", "pop", "drop", "clear"]);
const PROTECTED_HOME_PATHS = protectedPaths
  .filter(({ path: protectedPath }) => protectedPath.startsWith("~/"))
  .map(({ path: protectedPath }) => path.join(os.homedir(), protectedPath.slice(2)));

function isProtectedEnvBaseName(baseName) {
  return PROTECTED_ENV_BASENAME.test(baseName) && !SAFE_ENV_TEMPLATE_SUFFIX.test(baseName);
}

function isProtectedHomePath(absolutePath) {
  return PROTECTED_HOME_PATHS.some((protectedPath) => {
    if (protectedPath.endsWith("*")) return absolutePath.startsWith(protectedPath.slice(0, -1));
    return absolutePath === protectedPath || absolutePath.startsWith(`${protectedPath}/`);
  });
}

function realPathOf(filePath) {
  try {
    return fs.realpathSync(filePath);
  } catch {
    return filePath;
  }
}

function isProtectedFilePath(filePath, baseDirectory) {
  if (!filePath) return false;
  const absolutePath = path.resolve(baseDirectory, filePath);
  return [absolutePath, realPathOf(absolutePath)].some((candidatePath) =>
    isProtectedEnvBaseName(path.basename(candidatePath)) || isProtectedHomePath(candidatePath));
}

function denyProtectedRead(filePath, baseDirectory) {
  if (!isProtectedFilePath(filePath, baseDirectory)) return;
  denyPreToolUse(
    `Reading \`${filePath}\` directly is denied so secrets stay out of transcripts across Claude, Codex, and agy. ` +
    "Use an `.env.example` template, fake test values, or Glimmervoid's secrets tool instead.",
  );
}

function isAssignment(word) {
  return /^[A-Za-z_]\w*=/.test(word);
}

function isGuardedProgram(word) {
  const program = path.basename(word);
  return SHELL_READ_COMMANDS.has(program) || SHELL_PROGRAMS.has(program) || IRREVERSIBLE_ACTION_BY_PROGRAM.has(program);
}

function withoutWrapperArguments(words) {
  const programIndex = words.findIndex((word, index) => {
    if (word.startsWith("-") || isAssignment(word) || /^\d/.test(word)) return false;
    return isGuardedProgram(word) || !/^-[A-Za-z]$/.test(words[index - 1] ?? "");
  });
  return programIndex === -1 ? [] : words.slice(programIndex);
}

function withoutCommandPrefixes(words) {
  const [firstWord, ...laterWords] = words;
  if (firstWord === undefined) return [];
  if (isAssignment(firstWord) || SHELL_KEYWORDS.has(firstWord)) return withoutCommandPrefixes(laterWords);
  if (COMMAND_WRAPPER_WORDS.has(path.basename(firstWord))) return withoutCommandPrefixes(withoutWrapperArguments(laterWords));
  return words;
}

function shellScriptIn([program = "", ...programArguments]) {
  if (program === "eval") return programArguments.join(" ");
  if (!SHELL_PROGRAMS.has(path.basename(program))) return "";
  const scriptOptionIndex = programArguments.findIndex((word) => /^-\w*c$/.test(word));
  if (scriptOptionIndex === -1) return "";
  return programArguments.slice(scriptOptionIndex + 1).find((word) => !word.startsWith("-")) ?? "";
}

function pathsReadBy([program = "", ...programArguments]) {
  const programName = path.basename(program);
  if (!SHELL_READ_COMMANDS.has(programName)) return [];
  const operands = programArguments.filter((word) => !word.startsWith("-"));
  const hasLeadingPattern = PATTERN_FIRST_COMMANDS.has(programName) && !programArguments.some((word) => PATTERN_OPTION.test(word));
  return hasLeadingPattern ? operands.slice(1) : operands;
}

function withoutLeadingOptions(words, valueOptions) {
  let index = 0;
  while (index < words.length && words[index].startsWith("-")) index += valueOptions.has(words[index]) ? 2 : 1;
  return words.slice(index);
}

function hasFlag(words, shortLetter, ...longNames) {
  const shortFlag = new RegExp(`^-[A-Za-z]*${shortLetter}[A-Za-z]*$`);
  return words.some((word) => longNames.includes(word) || shortFlag.test(word));
}

function isDestructiveCheckout(checkoutArguments) {
  if (checkoutArguments.includes("--") || hasFlag(checkoutArguments, "f", "--force")) return true;
  const positionals = checkoutArguments.filter((word) => !word.startsWith("-"));
  return positionals.includes(".") || (positionals.length >= 2 && /^HEAD(?:$|[~^])/.test(positionals[0]));
}

function isStashLosingWork([action]) {
  return action === undefined || action.startsWith("-") || STASH_ACTIONS_LOSING_WORK.has(action);
}

function isForcePush(pushArguments) {
  return hasFlag(pushArguments, "f", "--force", "--mirror") || pushArguments.some((word) => word.startsWith("+"));
}

const IS_IRREVERSIBLE_BY_GIT_SUBCOMMAND = new Map([
  ["restore", () => true],
  ["reset", (words) => words.includes("--hard")],
  ["clean", (words) => !hasFlag(words, "n", "--dry-run")],
  ["switch", (words) => hasFlag(words, "f", "--force", "--discard-changes")],
  ["checkout", isDestructiveCheckout],
  ["stash", isStashLosingWork],
  ["push", isForcePush],
]);

function isIrreversibleGitCommand(words) {
  if (words.some((word) => IRREVERSIBLE_GIT_ALIAS.test(word))) return true;
  const [subcommand, ...subcommandArguments] = withoutLeadingOptions(words, GIT_GLOBAL_VALUE_OPTIONS);
  return IS_IRREVERSIBLE_BY_GIT_SUBCOMMAND.get(subcommand)?.(subcommandArguments) ?? false;
}

function isNpmPublish(words) {
  if (!words[0]?.startsWith("-")) return words[0]?.startsWith("pub") ?? false;
  const operands = words.filter((word) => !word.startsWith("-"));
  const publishIndex = operands.findIndex((word) => word.startsWith("pub"));
  return publishIndex !== -1 && !operands.slice(0, publishIndex).some((word) => word === "run" || word === "run-script");
}

function isRepositoryDeleteOrTokenPrint(words) {
  const [command, ...commandArguments] = withoutLeadingOptions(words, GH_VALUE_OPTIONS);
  const [action, ...actionArguments] = withoutLeadingOptions(commandArguments, GH_VALUE_OPTIONS);
  const ghAction = `${command} ${action}`;
  if (ghAction === "repo delete" || ghAction === "auth token") return true;
  if (ghAction === "auth status") return hasFlag(actionArguments, "t", "--show-token", "--show-token=true");
  return ghAction === "config get" && actionArguments.includes("oauth_token");
}

const DISCARD_ADVICE = "Undo your own edit to a tracked file with `git show HEAD:./<path> > <path>`, set work aside with `git diff --binary HEAD > <scratchpad>/set-aside.patch`, or ask the carbon unit before discarding changes or rewriting a remote branch.";
const OUTWARD_ADVICE = "Ask the carbon unit to run it.";
const IRREVERSIBLE_ACTION_BY_PROGRAM = new Map([
  ["git", { isDenied: isIrreversibleGitCommand, advice: DISCARD_ADVICE }],
  ["npm", { isDenied: isNpmPublish, advice: OUTWARD_ADVICE }],
  ["gh", { isDenied: isRepositoryDeleteOrTokenPrint, advice: OUTWARD_ADVICE }],
]);

function guardIrreversibleCommand(words) {
  const [program = "", ...programArguments] = words;
  const irreversibleAction = IRREVERSIBLE_ACTION_BY_PROGRAM.get(path.basename(program));
  if (!irreversibleAction?.isDenied(programArguments)) return;
  denyPreToolUse(`\`${words.join(" ")}\` is irreversible or exposes a login token, and is denied across Claude, Codex, and agy. ${irreversibleAction.advice}`);
}

function directoryAfter([program, target = os.homedir()], directory) {
  if (program !== "cd" && program !== "pushd") return directory;
  return target.startsWith("-") ? directory : path.resolve(directory, target);
}

function guardShellCommand(command, startDirectory) {
  let directory = startDirectory;
  for (const { words: commandWords, readPaths } of simpleCommandsIn(command)) {
    const words = withoutCommandPrefixes(commandWords);
    for (const readPath of [...readPaths, ...pathsReadBy(words)]) denyProtectedRead(readPath, directory);
    guardIrreversibleCommand(words);
    const nestedScript = shellScriptIn(words);
    if (nestedScript) guardShellCommand(nestedScript, directory);
    directory = directoryAfter(words, directory);
  }
}

export function guardIrreversibleActions(toolName, toolInput, { sessionDirectory, commandDirectory }) {
  if (toolName === "Bash") guardShellCommand(String(toolInput.command || ""), commandDirectory);
  if (toolName === "Bash") guardPullRequestBodyLength(String(toolInput.command || ""), commandDirectory);
  const toolReadPath = { Read: toolInput.file_path, Grep: toolInput.path }[toolName];
  if (typeof toolReadPath === "string") denyProtectedRead(toolReadPath.trim().replace(HOME_REFERENCE, () => os.homedir()), sessionDirectory);
}
