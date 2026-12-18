#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import v8 from "node:v8";
import { allow, COMMAND_START, COMMAND_WRAPPERS, denyPreToolUse, isAttendedMainLoopCall, nearestExistingDirectory, RAW_COMMIT_DENIAL_OPENING, readPayload } from "./hook-io.mjs";
import { importOrReport } from "./lazy-import.mjs";
import { declaredAgent, fileChangesOf } from "./agent-payload.mjs";
import { childTemplateHandOffDenial, hasSkillRunInSession, isSkillRun } from "./skill-run.mjs";
import { NO_UPSTREAM, specsDirectory } from "../skills/specifying/lib/spec-location.mjs";

v8.setFlagsFromString("--enable-experimental-regexp-engine");

const SPEC_GATE_MARKER = "[spec-gate]";
const EDIT_TOOLS = new Set(["Edit", "Write", "MultiEdit"]);
const SPEC_GATE_DENIAL_OPENING = `${SPEC_GATE_MARKER} This is the first repo edit`;
const SPEC_GATE_RETRY_OPENING = `${SPEC_GATE_MARKER} This retry`;
const GIT_GLOBAL_OPTIONS = String.raw`(?:\s+(?:-[Cc]\s+\S+|--(?:git-dir|work-tree|namespace|exec-path|super-prefix|config-env)\s+\S+|--?[A-Za-z][\w-]*(?:=\S+)?))*`;
const GIT_ALIAS_TO_COMMIT_OR_PUSH = String.raw`-c\s*(?:alias\.[^=\s]+=\S*|"alias\.[^"=]+=[^"]*|'alias\.[^'=]+=[^']*)\b(?:commit|push)\b`;
const GIT_INVOCATION = String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}['"\\]*(?:\S*/)?git['"]?${GIT_GLOBAL_OPTIONS}\s+`;
const GIT_COMMIT_OR_PUSH = new RegExp(
  String.raw`${GIT_INVOCATION}(?:(?:commit|push)(?=\s|$|[;&|)'"])|${GIT_ALIAS_TO_COMMIT_OR_PUSH})`,
  "m",
);
const SAME_COMMAND_TEXT = String.raw`(?:[^;&|\n]|\\\n)*?`;
const GIT_HOOK_BYPASS = new RegExp(
  String.raw`${GIT_INVOCATION}(?:(?:commit|push)\b${SAME_COMMAND_TEXT}\s--no-veri(?:fy?)?|commit\b${SAME_COMMAND_TEXT}\s-[aqsv]*n[A-Za-z]*)(?=[\s=;&|)'"]|$)`,
  "m",
);
const GLIMMERVOID_SPAWN_OR_SEND = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}['"\\]*(?:\S*/)?glimmervoid['"]?\s+(?:spawn|send)(?=\s|$)`, "m");
const HOOKS_DISABLED_SETTING = /\bcore\.hooksPath\b|\bHUSKY=0\b/;
const LANDING_SKILLS = ["landing", "opening-prs"];
const GH_CALL = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}['"\\]*(?:\S*/)?gh['"]?(?=\s|$)([^;&|\n]*)`, "gm");
const GH_GLOBAL_OPTION_TAKING_VALUE = /^(?:-R|--repo|--hostname)$/;
const GH_PROSELESS_ACTIONS_BY_COMMAND = new Map([
  ["pr", new Set(["view", "list", "status", "diff", "checks", "checkout", "ready"])],
  ["issue", new Set(["view", "list", "status"])],
  ["repo", new Set(["view", "list", "clone", "fork", "sync"])],
  ["release", new Set(["view", "list", "download"])],
  ["label", new Set(["list"])],
  ["secret", new Set(["list"])],
  ["variable", new Set(["list", "get"])],
  ["cache", new Set(["list"])],
]);
const GH_PROSELESS_COMMANDS = new Set(["auth", "browse", "config", "extension", "help", "run", "search", "stack", "workflow", "--version", "--help"]);
const GH_PR_CREATE_ACTIONS = new Set(["create", "new"]);
const GH_PULLS_COLLECTION_PATH = /^\/?repos\/[^/\s]+\/[^/\s]+\/pulls\/?$/;
const GH_API_WRITE_FLAG = /^(?:-[fF]|--field|--raw-field|--input)/;
const GH_API_METHOD_FLAG = /^(?:-X|--method)(?:=?(.*))$/;

const VOICE_REASON =
  "Posting prose to GitHub as the carbon unit (a PR, issue, or release) needs the writing-in-voice skill loaded first: run /writing-in-voice, draft the body to its rules and lint, then post. ai/AGENTS.md <writing_as_me>.";
const AGENT_VOICE_REASON =
  "A pull request comment, review, or review-thread reply an agent posts is written as the agent: run /writing-as-agent, draft the body on its GitHub path and lint, append the Glimmervoid footer, then post.";
const AGENT_FOOTER_TEXT = "Not written by a human";
const AGENT_FOOTER_LINE = "<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>";
const FOOTER_REASON =
  `A pull request comment, review, or review-thread reply an agent posts is drafted with /writing-as-agent and ends with the Glimmervoid footer, so readers know an agent wrote it. Append this line to the body, then post: ${AGENT_FOOTER_LINE}`;
const WRITTEN_FIRST_BODY_FILE_REASON =
  "This gh comment or review posts a body file the same command writes, and the footer check runs before the command does, so it cannot read that file yet. Write the body file in its own earlier call, then post it.";
const UNRESOLVED_BODY_FILE_REASON =
  "The footer check cannot tell which file this gh comment or review posts. Name its body file by a literal absolute path, or one assigned in this same command, so the check can read it for the Glimmervoid footer.";
const UNPARSED_DIRECTORY_CHANGE = /\b(?:env|sudo)\b[^;&|\n]*\s(?:-C|-D|--chdir)\b|(?:^|[\s;&|(])\S*\\\S*(?=\s)/;
const GH_COMMENT_API_PATH = /(?:^|\/)(?:comments|replies|reviews)(?:\/\d+(?:\/events)?)?(?:\?|$)/;
const GH_COMMENT_MUTATION = /\b(?:add|submit|update)\w*(?:Comment|Review)\w*/;
const GH_COMMENT_MUTATION_NAME = /^(?:add|submit|update)\w*(?:Comment|Review)\w*$/;
const GH_API_OPTION_TAKING_VALUE = /^(?:-[fFHqXpt]|--(?:field|raw-field|header|hostname|input|jq|method|preview|template|cache))$/;
const GH_BODY_WRITE_METHODS = new Set(["POST", "PATCH", "PUT"]);
const GH_BODY_FILE_FLAG = /^(?:--body-file|-F|--field|--input)$/;
const GH_FIELD_FILE_VALUE = /^(?:-F|--field=?)?[^=@\s-][^=@\s]*=@(.+)$/;
const UPSTREAM_CLAUSE = /\bUpstream:[ \t]*(.*)$/gm;
const CHANGE_AT_SOURCE_LABEL = /\(change at the source\)/i;
const SKILLS_ENDING_SPECIFYING = [...LANDING_SKILLS, "gating-reviews", "reviewing-prs"];
const NEXT_SUBSKILL_BY_STATUS = { sketch: "grill.md", grilled: "slice.md", sliced: "challenge.md" };
const RULED_OUT_CLAUSE = /\S.*\bruled out (?:by\s+\S|(?:because|since)\s+\w+\W+\w)/i;
const SPEC_ARCHIVE_RUN = /\bnode\s+(?:-\S+\s+)*\S*specifying\/archive\.ts\s/;
const INTERPRETER_EVAL_FLAG = String.raw`\b(?:(?:node|nodejs|bun|deno)(?:\s+-\S+)*\s+(?:-[ep]|--eval|--print)|(?:perl|ruby)(?:\s+-\S+)*\s+-\w*[eE]|php(?:\s+-\S+)*\s+-r|osascript(?:\s+-\S+)*\s+-e)`;
const SHELL_EVALUATES_NEXT_WORD = new RegExp(String.raw`(?:\b(?:ba|z|da|k)?sh\s+(?:-\S+\s+)*-c|\beval|\s-c|${INTERPRETER_EVAL_FLAG})\s*$`);
const SHELL_WORD_ON_LINE = /(?:^|[;&|(\s])(?:\S*\/)?(?:(?:ba|z|da|k)?sh|eval)(?=$|[\s;&|)])/;
const COMMAND_STRING_RUNNER = /(?:^|\s)(?:\S*\/)?(?:watch|ssh|su|tmux|screen|script|parallel|runuser|flock|nsenter|chroot|docker|kubectl|podman)\b/;
const HEREDOC = /<<-?[ \t]*(['"]?)([A-Za-z_]\w*)\1([^\n]*\n)([\s\S]*?\n)?([ \t]*\2[ \t]*(?=\n|$))/g;
const PATTERN_KILL_CALL = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}(?:\S*/)?(pkill|pgrep)((?:\s+(?:'[^']*'|"(?:\\.|[^"\\])*"|\\.|[^\s;&|)\x60'"\\])+)*)`, "gm");
const KILL_COMMAND_WORD = /(?:^|[\s;&|({\x60])(?:\S*\/)?kill(?=$|[\s;&|)\x60])/m;
const PKILL_FULL_FLAG = /^(?:--full|-[A-Za-z]*f[A-Za-z]*)$/;
const CASE_INSENSITIVE_OPTION = /^(?:--ignore-case|-[A-Za-z]*i[A-Za-z]*)$/;
const SIGNAL_OPTION = /^-(?:\d+|[A-Z][A-Z0-9+-]+)$/;
const VALUE_TAKING_SHORT_OPTIONS = new Set("dgGPstuUFr");
const VALUE_TAKING_LONG_OPTION = /^--(?:delimiter|signal|group|pgroup|parent|session|terminal|euid|uid|pidfile|runstates|ns|nslist|cgroup|env)$/;
const QUOTE_AWARE_WORD = /(?:'[^']*'|"(?:\\.|[^"\\])*"|[^\s'"])+/g;
const SHELL_WORD_PART = /'([^']*)'|"((?:\\.|[^"\\])*)"|\\(.)|([^'"\\]+)/gs;
const SINGLE_QUOTED_LITERAL = /(?<![$\\])'[^']*'/g;
const REDIRECTION_OPERATOR_WORD = /^(?:\d*|&)[<>][<>&|]*$/;
const REDIRECTION_WORD = /^(?:\d*|&)[<>]/;
const SHELL_EXPANSION = /\$[\w{('"]|\x60/;
const BRACKET_CLASS = /\[[^\]]+\]/;
const POSIX_CHARACTER_CLASS = /\[:([a-z]+):\]/y;
const JAVASCRIPT_RANGE_BY_POSIX_CLASS = new Map([
  ["alpha", "a-zA-Z"],
  ["digit", "0-9"],
  ["alnum", "a-zA-Z0-9"],
  ["upper", "A-Z"],
  ["lower", "a-z"],
  ["space", "\\s"],
  ["blank", " \\t"],
  ["xdigit", "0-9A-Fa-f"],
  ["punct", "!-\\/:-@\\[-`{-~"],
  ["cntrl", "\\x00-\\x1f\\x7f"],
  ["print", "\\x20-\\x7e"],
  ["graph", "\\x21-\\x7e"],
]);
const JAVASCRIPT_ESCAPE_BY_ERE_ESCAPE = new Map([
  ["<", "\\b"],
  [">", "\\b"],
  ["w", "\\w"],
  ["W", "\\W"],
  ["s", "\\s"],
  ["S", "\\S"],
  ["b", "\\b"],
  ["B", "\\B"],
]);
const ERE_LITERAL_ESCAPES = new Set(".[]{}()*+?^$|\\/");
const OUTPUT_REDIRECT = /(?:^|[^<>&\d=-])(?:\d|&)?>>?(?![&>(=])[ \t]*([^\s;&|()<>]*)/g;
const FILE_WRITING_COMMAND = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}(?:\S*/)?(tee|sed|perl|ruby|patch|git${GIT_GLOBAL_OPTIONS}\s+apply)(?=\s|$)([^;&|\n]*)`, "gm");
const FIND_EXEC_EDIT = /-(?:exec|execdir|ok|okdir)\s+(?:\S*\/)?(sed|perl|ruby)(?=\s)([^;&|\n]*)/g;
const DIRECTORY_CHANGE = /(?<![\w./~$-])\\?(?:cd|pushd|popd)(?![\w./-])(?:[ \t]+([^\s;&|)]+))?/g;
const LEADING_DIRECTORY_CHANGE = /^(?:cd|pushd)[ \t]+([^\s;&|)]+)$/;
const UNCONDITIONAL_SEPARATORS = new Set(["", ";", "\n", "&&"]);
const DIRECTORY_STACK_OR_OPTION_WORD = /^(?:[+-]|~[+-])/;
const CDPATH_SEARCHED_WORD = /^(?![./~])/;
const COMMAND_SUBSTITUTION = /\$\(|`/;
const MAX_CANDIDATE_FOLDERS = 32;
const VARIABLE_REFERENCE = /\$(?:\{([A-Za-z_]\w*)\}|([A-Za-z_]\w*))/g;
const MKTEMP_ASSIGNMENT = /^(?:export\s+)?([A-Za-z_]\w*)="?\$\(mktemp((?:\s+(?:-[dqu]+|--directory|--quiet|--dry-run))*)\)"?$/;
const SESSION_TEMPORARY_VARIABLES = ["TMPDIR", "CLAUDE_CODE_TMPDIR"];
const SHELL_NAME_BINDING = /(?:^|[\s;&|(])(?:declare|typeset|export|local|readonly|read|mapfile|readarray|printf\s+-v|unset)(?=\s)/;
const PLAIN_ASSIGNMENT = /^(?:export\s+)?([A-Za-z_]\w*)=((?:'[^']*'|"[^"\\`$]*(?:\$\{?[A-Za-z_]\w*\}?[^"\\`$]*)*"|[^\s'"\\`])*)$/;
const CONDITIONAL_OR_SUBSHELL_CODE = /(?:^|[\s;&|])(?:if|then|elif|else|fi|for|while|until|do|done|case|esac|select|function|\{|\}|#\S*)(?=$|[\s;&|])|(?<!\$)\(|`|\bcoproc\b/;
const RUNTIME_REBINDING = /(?:^|[\s;&|(])(?:source|\.|eval|(?:declare|typeset|local)\s+-\w*n\w*)(?=\s)|<\(/;
const TEXT_TOOL_PATTERN_ARGUMENT = /(?<=(?:^|[\s;&|(])(?:sed|grep|egrep|awk)(?:\s+(?:-[^\s']*|'[^'\n"]*'))*\s+)'[^'\n"]*'/g;
const STATEMENT_SEPARATOR =/^(?:&&|\|\||;;|[;\n|&])/;
const SHELL_RUNS_NEXT_WORD = /(?:\b(?:ba|z|da|k)?sh\s+(?:-\S+\s+)*-[A-Za-z]*c|\beval)\s*$/;
const IN_PLACE_FLAG = /^(?:-[A-Za-z0-9]*i|--in-place)/;
const SUFFIX_TAKING_IN_PLACE_FLAG = /^-[A-Za-z0-9]*i$/;
const EMPTY_SINGLE_QUOTED_WORD = "''";
const SCRIPT_TAKING_FLAG = /^(?:--expression|-f|--file)$/;
const ATTACHED_SCRIPT_FLAG = /^(?:--(?:expression|file)=|-e.)/;
const INLINE_SCRIPT_FLAG = /^-[A-Za-z0-9]*e$/;
const UNRESOLVABLE_PATH_CHARACTERS = /[$`*?[{]/;
const UNRESOLVED_TARGET_NAME = "unresolved-write-target";
const LITERAL_WORD = /^[\w.:/@+=-]+$/;
const INERT_WORD = /^(?:[\w.:/@+=-]+|'[^']*'|"[^"$`\\]*")$/;
const ABSOLUTE_LITERAL_PATH = /^\/[\w.:/@+=-]*$/;
const DRY_RUN_PUSH_OPTIONS = new Set(["--dry-run", "-n", "--verbose", "-v", "--quiet", "-q", "--porcelain", "--set-upstream", "-u", "--force", "-f", "--tags"]);

const SLACK_SEND_TOOL = /^mcp__.*slack.*__slack_(?:send_message|schedule_message|send_message_draft)$/i;
const TEAM_REVIEW_POST_CALL = /(?:^|[\s;&|(])(?:\S*\/)?cli\.ts\s+post(?=\s|$)/;
const AGENT_SLACK_MARKER = ":robot-blue:";
const SLACK_MARKER_REASON =
  `A Slack message an agent sends opens with \`${AGENT_SLACK_MARKER}\`, since a post from the carbon unit's token otherwise reads as theirs. ` +
  "Add the opener and send again, drafted with /writing-as-agent on its Slack path. Text the carbon unit dictated in their latest prompt, or approved this turn after it was shown in the reply before that prompt, passes verbatim without it.";
const SLACK_THREAD_REPLY_REASON =
  "A Slack reply inside a thread posts only with the carbon unit's approval of its exact text, since a reply from their token answers a teammate in their name. " +
  "Show the draft on its own lines in your reply and send it once their next prompt says to (send, post, reply, respond, go ahead, yes, approved, lgtm) and holds no word that holds it back (no, not, wait, but, instead); " +
  `text they dictated in their latest prompt as a whole line or quoted span passes verbatim. The \`${AGENT_SLACK_MARKER}\` opener does not stand in for that approval.`;
const SLACK_GO_AHEAD = /\b(?:send|post|reply|respond|go ahead|yes|approved?|lgtm|looks good|ship it)\b/i;
const SLACK_HOLD_BACK = /\b(?:no|not|never|wait|hold|stop|but|instead)\b|n['’]t\b/i;
const SPAN_OPENING_DELIMITER = /[\n:>"'`“‘*_]/;
const SPAN_CLOSING_DELIMITER = /[\n"'`”’*_]/;
const TEAM_REVIEW_POST_SHAPE_REASON =
  `The ${AGENT_SLACK_MARKER} check reads a team-review post's message file before the post runs, so the post runs alone in its Bash call, with no cd, redirect, or variable, after the message file was written in an earlier call: \`node <checkout>/team-review/cli.ts post [<channel-id>] <message file>\`.`;
const INTERRUPTED_PROMPT = /^\[Request interrupted by user/;
const MERGE_CONCLUSION_FLAGS = new Set(["--no-edit", "-q", "--quiet"]);

const RAW_COMMIT_REASON =
  `${RAW_COMMIT_DENIAL_OPENING}, so every landing commits a tree a review gate stamped. ` +
  "Run the review gate (the intent's gate, else /gating-reviews), then /landing, which also commits without pushing (land.ts --no-push) when asked; /gating-reviews stamps a pure rename or a reviewer's suggestion applied verbatim without a review pass. " +
  "Never commit a WIP set-aside to integrate mainline: uncommitted work proceeds behind mainline, land.ts --promote rebases the landed commit onto it, and a conflict there resolves through landing recovery; work that needs mainline's new code before it can be finished is set aside as a patch instead: `git diff --binary HEAD > <scratchpad>/set-aside.patch`, unstage with `git reset -q`, delete each file the patch adds (`git apply --summary` names them as create mode), restore each other changed file with `git show HEAD:./<path> > <path>`, integrate mainline, then `git apply --3way <scratchpad>/set-aside.patch`. " +
  "A `git commit` taking only --no-edit, -q, or -m <message> that concludes an in-progress merge (MERGE_HEAD not yet in HEAD) passes on its own, like `git merge --continue`. Commits already made (a mainline sync's merge) push through /landing's land.ts with no message, which withholds any commit no review recorded. " +
  "A commit into a throwaway repo under the hook's system temp folder (`os.tmpdir()`, usually /tmp) or the session scratchpad passes as its own call, `git -C <literal absolute path> commit`, once the repo exists, the path written out rather than held in a variable. " +
  "A carbon unit who wants a raw commit runs it themselves with `! git ...`.";

const RAW_PR_CREATE_REASON =
  "Raw `gh pr create` is denied outside /opening-prs, so every new PR follows the repo's rules and its extensions' closing steps, such as the Slack message. Run /opening-prs, which opens the PR itself.";

const HOOK_BYPASS_REASON =
  "`git commit` or `git push` with --no-verify, `git commit -n`, or hooks turned off through core.hooksPath or HUSKY=0 skips the repo's hooks, which silences a check instead of fixing it. " +
  "Rerun without the flag and fix what the hook reports; a carbon unit who wants to skip hooks runs the command themselves with `! git ...`.";

function upstreamQuestionReason(unweighedQuestions) {
  const defects = unweighedQuestions.map(({ header, defect }) => `${header} (${defect})`).join("; ");
  return (
    `A /specifying question round must weigh a change at the source, and these questions do not: ${defects}. ` +
    "Give each one an option whose label carries `(change at the source)` when one is workable, else an `Upstream: <alternative>, ruled out by <evidence>` (or `because`/`since <reason>`) clause in the question, else an `Upstream: none: <reason>` clause when nothing sits above the choice."
  );
}

function misorderedSourceQuestionReason(misorderedHeaders) {
  return (
    `A /specifying question lists its \`(change at the source)\` option below another option: ${misorderedHeaders.join(", ")}. ` +
    "Move that option to first in each one; `(Recommended)` still goes to the option with the best design."
  );
}

const KILL_SELF_MATCH_REASON =
  "A kill by pattern (pkill -f, or pgrep -f feeding kill) matches full command lines, and this pattern matches text in this same Bash call, which its own shell carries, so the call kills itself. " +
  "Run the kill in its own Bash call with one character of the pattern bracketed ('[n]ode server'), so the pattern no longer matches its own text.";

const SPEC_FILE_RULE = "A task list entry, findings doc, or prompt is not a design spec: resume one by reading its file under ~/.agents/specs, which clears this gate.";
const STATED_SKIP_CASE = /\b(?:typo|mechanical|dictated|verbatim)\b|\b(?<!(?:\bnot|n't|\bnever|\bno),?\s+)skip(?:ping)? (?:the )?(?:\/?specifying|spec)\b|\bsaid (?:to )?skip\b/i;
const CHOSEN_ANSWER = /"="([^"]*)"/g;

function chosenAnswers(questionResultText) {
  return [...questionResultText.matchAll(CHOSEN_ANSWER)].map((match) => match[1]);
}

const AGENTS_WITH_REPLY_EVENTS = new Set(["claude", "agy"]);
const UNRESOLVED_BASH_TARGET_RULE = "A Bash write whose target path or folder the gate cannot resolve counts as a repo edit wherever the session runs, so a write outside the repo spells its whole path out literally.";
const BESIDE_RETRY_TIMING = "text sent beside a denied retry counts from the next attempt";
const SPEC_GATE_REASON =
  `${SPEC_GATE_MARKER} This is the first repo edit in a session that never ran /specifying. ` +
  "Any change that involves a choice goes through /specifying first: a feature, a behavior change, a refactor, a new skill, hook, agent, or config, a non-trivial bug fix, or a multi-file change. Run /specifying now. " +
  `Retry this same edit only for a typo or mechanical edit with no decision in it, an edit the carbon unit dictated verbatim, or when the carbon unit said to skip /specifying, and name which in a reply before the retry, since ${BESIDE_RETRY_TIMING}; "small" or "obvious" is not an exemption. ` +
  `${SPEC_FILE_RULE} ${UNRESOLVED_BASH_TARGET_RULE}`;
const SPEC_GATE_UNSTATED_REASON =
  `${SPEC_GATE_RETRY_OPENING} follows a spec-gate denial with no reply naming a case where /specifying does not apply. ${SPEC_FILE_RULE} ` +
  `Name the case (a typo or mechanical edit, an edit the carbon unit dictated verbatim, or the carbon unit said to skip /specifying) in a reply; ${BESIDE_RETRY_TIMING}. Otherwise run /specifying. ${UNRESOLVED_BASH_TARGET_RULE}`;

async function* sessionEvents(transcriptPath) {
  const sessionTranscript = await importOrReport(() => import("./session-transcript.mjs"));
  yield* sessionTranscript.sessionEvents(transcriptPath);
}

async function hasSkillRunSinceLastPrompt(transcriptPath, skillNames) {
  let hasSkillRun = false;
  for await (const event of sessionEvents(transcriptPath)) {
    if (event.kind === "prompt") hasSkillRun = false;
    if (skillNames.some((skillName) => isSkillRun(event, skillName))) hasSkillRun = true;
  }
  return hasSkillRun;
}

function isSpecArchiveCall(event) {
  return event.kind === "toolUse" && event.name === "Bash" && SPEC_ARCHIVE_RUN.test(String(event.input?.command ?? ""));
}

async function isSpecifyingUnfinished(transcriptPath) {
  let isUnfinished = false;
  const archiveCallIds = new Set();
  for await (const event of sessionEvents(transcriptPath)) {
    if (isSpecArchiveCall(event)) archiveCallIds.add(event.id);
    if (isSkillRun(event, "specifying")) isUnfinished = true;
    const isArchived = event.kind === "toolResult" && !event.isError && archiveCallIds.has(event.toolUseId);
    if (isArchived || SKILLS_ENDING_SPECIFYING.some((skillName) => isSkillRun(event, skillName))) isUnfinished = false;
  }
  return isUnfinished;
}

function upstreamLineDefect(upstreamText) {
  const upstream = upstreamText.trim();
  if (/^none\b/i.test(upstream)) {
    if (NO_UPSTREAM.test(upstream)) return null;
    return "its `Upstream: none` clause needs `none: <reason>` with a reason of two or more words";
  }
  if (RULED_OUT_CLAUSE.test(upstream)) return null;
  return "its Upstream clause names no `ruled out by <evidence>`, `ruled out because <reason>`, or `ruled out since <reason>` and is not `none: <reason>`";
}

function changeAtSourceOptionIndex(question) {
  const options = Array.isArray(question?.options) ? question.options : [];
  return options.findIndex((option) => CHANGE_AT_SOURCE_LABEL.test(String(option?.label || "")));
}

function upstreamDefect(question) {
  if (!question || typeof question !== "object") return "it is not a question object";
  if (changeAtSourceOptionIndex(question) !== -1) return null;
  const questionText = String(question.question || "");
  const lineDefects = [...questionText.matchAll(UPSTREAM_CLAUSE)].map((match) => upstreamLineDefect(match[1]));
  if (lineDefects.includes(null)) return null;
  if (lineDefects.length > 0) return lineDefects[0];
  return "it has no `Upstream:` clause and no `(change at the source)` option";
}

function questionHeader(question) {
  return String(question?.header || question?.question || "a question");
}

async function guardUpstreamQuestions(toolInput, transcriptPath) {
  const questions = Array.isArray(toolInput.questions) ? toolInput.questions : [];
  const unweighedQuestions = questions
    .map((question) => ({ header: questionHeader(question), defect: upstreamDefect(question) }))
    .filter(({ defect }) => defect !== null);
  const misorderedHeaders = questions.filter((question) => changeAtSourceOptionIndex(question) > 0).map(questionHeader);
  if (unweighedQuestions.length === 0 && misorderedHeaders.length === 0) return;
  if (!(await isSpecifyingUnfinished(transcriptPath))) return;
  const reasons = [];
  if (unweighedQuestions.length > 0) reasons.push(upstreamQuestionReason(unweighedQuestions));
  if (misorderedHeaders.length > 0) reasons.push(misorderedSourceQuestionReason(misorderedHeaders));
  denyPreToolUse(reasons.join(" "));
}

function isInsideDirectory(filePath, directory) {
  const relativePath = path.relative(directory, filePath);
  return relativePath === "" || (!relativePath.startsWith("..") && !path.isAbsolute(relativePath));
}

function isSpecGateDenial(event, editToolUseIds, denialOpening = SPEC_GATE_DENIAL_OPENING) {
  if (event.kind !== "toolResult" || !event.text.includes(denialOpening)) return false;
  if (declaredAgent() !== "claude") return editToolUseIds.has(event.toolUseId);
  return event.isError && event.text.startsWith("PreToolUse:");
}

function retryDenialReason(repliesSinceDenial) {
  if (!AGENTS_WITH_REPLY_EVENTS.has(declaredAgent())) return null;
  return repliesSinceDenial.some((replyText) => STATED_SKIP_CASE.test(replyText)) ? null : SPEC_GATE_UNSTATED_REASON;
}

async function specGateDenialReason(transcriptPath, specsDirectory) {
  const editToolUseIds = new Set();
  const questionToolUseIds = new Set();
  let repliesSinceDenial = null;
  for await (const event of sessionEvents(transcriptPath)) {
    if (["specifying", "gating-reviews"].some((skillName) => isSkillRun(event, skillName))) return null;
    if (event.kind === "toolUse" && EDIT_TOOLS.has(event.name)) editToolUseIds.add(event.id);
    if (event.kind === "toolUse" && event.name === "AskUserQuestion") questionToolUseIds.add(event.id);
    if (isSpecGateDenial(event, editToolUseIds)) {
      repliesSinceDenial = [];
      continue;
    }
    if (repliesSinceDenial && event.kind === "reply") repliesSinceDenial.push(event.text);
    if (repliesSinceDenial && event.kind === "toolResult" && questionToolUseIds.has(event.toolUseId)) repliesSinceDenial.push(...chosenAnswers(event.text));
    if (event.kind !== "toolUse" || event.name !== "Read") continue;
    const readPath = String(event.input.file_path || "");
    if (path.isAbsolute(readPath) && isInsideDirectory(readPath, specsDirectory)) return null;
  }
  return repliesSinceDenial ? retryDenialReason(repliesSinceDenial) : SPEC_GATE_REASON;
}

function isInsideGitWorktree(filePath) {
  const gitProbe = spawnSync("git", ["-C", nearestExistingDirectory(filePath), "rev-parse", "--is-inside-work-tree"], {
    encoding: "utf8",
    timeout: 2000,
    killSignal: "SIGKILL",
    stdio: ["ignore", "pipe", "ignore"],
  });
  return gitProbe.status === 0 && gitProbe.stdout.trim() === "true";
}

function maskLiteralHeredocBodies(command) {
  return command.replace(HEREDOC, (heredoc, quote, delimiter, header, body = "", terminator, offset) => {
    const textBeforeHeredoc = command.slice(command.lastIndexOf("\n", offset) + 1, offset);
    const isShellInput = SHELL_WORD_ON_LINE.test(`${textBeforeHeredoc} ${header}`);
    const canExpandCommands = quote === "" && /\$\(|`/.test(body);
    if (isShellInput || canExpandCommands) return heredoc;
    return `<<${quote}${delimiter}${quote}${header}${terminator}`;
  });
}

function isRunAsShellCommand(textBeforeQuote) {
  const currentCommandText = textBeforeQuote.split(/[;&|\n]/).pop();
  return SHELL_EVALUATES_NEXT_WORD.test(textBeforeQuote) || SHELL_RUNS_NEXT_WORD.test(textBeforeQuote) || COMMAND_STRING_RUNNER.test(currentCommandText);
}

function maskSingleQuotedText(command, { shouldMaskInertDoubleQuotes = false } = {}) {
  let maskedCommand = "";
  let index = 0;
  let isInsideDoubleQuotes = false;
  while (index < command.length) {
    const character = command[index];
    if (character === "\\") {
      maskedCommand += command.slice(index, index + 2);
      index += 2;
      continue;
    }
    if (character === '"' && shouldMaskInertDoubleQuotes) {
      const closingIndex = closingQuoteIndex(command, index);
      if (closingIndex === -1) return maskedCommand + command.slice(index);
      const quotedWord = command.slice(index, closingIndex + 1);
      if (/\$\(|`/.test(quotedWord)) return maskedCommand + maskSingleQuotedText(command.slice(index));
      const isInert = /\s/.test(quotedWord) && !isRunAsShellCommand(maskedCommand);
      maskedCommand += isInert ? '""' : quotedWord;
      index = closingIndex + 1;
      continue;
    }
    if (character === '"') isInsideDoubleQuotes = !isInsideDoubleQuotes;
    if (character !== "'" || isInsideDoubleQuotes) {
      maskedCommand += character;
      index += 1;
      continue;
    }
    const closingIndex = command.indexOf("'", index + 1);
    if (closingIndex === -1) return maskedCommand + command.slice(index);
    const quotedText = command.slice(index, closingIndex + 1);
    const isEvaluatedByShell = SHELL_EVALUATES_NEXT_WORD.test(maskedCommand);
    maskedCommand += isEvaluatedByShell || !/\s/.test(quotedText) ? quotedText : "''";
    index = closingIndex + 1;
  }
  return maskedCommand;
}

function optionTakesNextWord(optionWord) {
  if (SIGNAL_OPTION.test(optionWord)) return false;
  if (optionWord.startsWith("--")) return VALUE_TAKING_LONG_OPTION.test(optionWord);
  const optionLetters = [...optionWord.slice(1)];
  return optionLetters.findIndex((letter) => VALUE_TAKING_SHORT_OPTIONS.has(letter)) === optionLetters.length - 1;
}

function patternKillArguments(argumentText) {
  const words = argumentText.match(QUOTE_AWARE_WORD) ?? [];
  const optionWords = [];
  const operandWords = [];
  for (let index = 0; index < words.length; index += 1) {
    const word = words[index];
    if (REDIRECTION_OPERATOR_WORD.test(word)) {
      index += 1;
      continue;
    }
    if (REDIRECTION_WORD.test(word)) continue;
    if (!word.startsWith("-") || word === "-") {
      operandWords.push(word);
      continue;
    }
    optionWords.push(word);
    if (optionTakesNextWord(word)) index += 1;
  }
  return { optionWords, patternWord: operandWords[0] ?? "" };
}

function unquotedShellWord(word) {
  return [...word.matchAll(SHELL_WORD_PART)]
    .map(([, singleQuoted, doubleQuoted, escapedCharacter, bareText]) => singleQuoted ?? doubleQuoted?.replace(/\\([$`"\\\n])/g, "$1") ?? escapedCharacter ?? bareText)
    .join("");
}

function javascriptBracketExpression(erePattern, openingIndex, foldCase) {
  let index = openingIndex + 1;
  let javascriptClass = "[";
  if (erePattern[index] === "^") {
    javascriptClass += "^";
    index += 1;
  }
  if (erePattern[index] === "]") {
    javascriptClass += "\\]";
    index += 1;
  }
  while (index < erePattern.length && erePattern[index] !== "]") {
    POSIX_CHARACTER_CLASS.lastIndex = index;
    const posixClass = POSIX_CHARACTER_CLASS.exec(erePattern);
    if (posixClass !== null) {
      const javascriptRange = JAVASCRIPT_RANGE_BY_POSIX_CLASS.get(posixClass[1]);
      if (javascriptRange === undefined) return null;
      javascriptClass += foldCase(javascriptRange);
      index += posixClass[0].length;
      continue;
    }
    if (erePattern[index] === "[" && "=.".includes(erePattern[index + 1] ?? "]")) return null;
    javascriptClass += "\\[]^".includes(erePattern[index]) ? `\\${erePattern[index]}` : foldCase(erePattern[index]);
    index += 1;
  }
  if (index >= erePattern.length) return null;
  return { javascriptClass: `${javascriptClass}]`, nextIndex: index + 1 };
}

function javascriptPatternFromEre(erePattern, foldCase) {
  let javascriptPattern = "";
  let index = 0;
  while (index < erePattern.length) {
    const character = erePattern[index];
    if (character === "[") {
      const bracketExpression = javascriptBracketExpression(erePattern, index, foldCase);
      if (bracketExpression === null) return null;
      javascriptPattern += bracketExpression.javascriptClass;
      index = bracketExpression.nextIndex;
      continue;
    }
    if (character !== "\\") {
      javascriptPattern += foldCase(character);
      index += 1;
      continue;
    }
    const escapedCharacter = erePattern[index + 1] ?? "";
    const javascriptEscape = JAVASCRIPT_ESCAPE_BY_ERE_ESCAPE.get(escapedCharacter) ?? (ERE_LITERAL_ESCAPES.has(escapedCharacter) ? `\\${escapedCharacter}` : null);
    if (javascriptEscape === null) return null;
    javascriptPattern += javascriptEscape;
    index += 2;
  }
  return javascriptPattern;
}

function linearTimeRegexOrNull(patternWord, foldCase) {
  if (SHELL_EXPANSION.test(patternWord.replace(SINGLE_QUOTED_LITERAL, ""))) return null;
  const javascriptPattern = javascriptPatternFromEre(unquotedShellWord(patternWord), foldCase);
  if (javascriptPattern === null) return null;
  try {
    return new RegExp(javascriptPattern, "ls");
  } catch {
    return null;
  }
}

function processCommandLinesOf(command) {
  const snapshotPath = path.join(os.homedir(), ".claude", "shell-snapshots", "snapshot-bash-0-0.sh");
  const workingDirectoryFilePath = path.join(process.env.CLAUDE_CODE_TMPDIR || os.tmpdir(), "claude-0000-cwd");
  const evalQuotedCommand = command.replaceAll("'", `'"'"'`);
  const claudeCodeBashToolShell = `/bin/bash -c source ${snapshotPath} 2>/dev/null || true && shopt -u extglob 2>/dev/null || true && { \\builtin unalias -- 'which'; \\builtin unset -f -- 'which'; } >/dev/null 2>&1 || true && eval '${evalQuotedCommand}' && pwd -P >| ${workingDirectoryFilePath}`;
  return [command, claudeCodeBashToolShell];
}

function isSelfMatchingKill(argumentText, command) {
  const { optionWords, patternWord } = patternKillArguments(argumentText);
  if (patternWord === "" || !optionWords.some((word) => PKILL_FULL_FLAG.test(word))) return false;
  const isCaseInsensitive = optionWords.some((word) => CASE_INSENSITIVE_OPTION.test(word));
  const foldCase = isCaseInsensitive ? (text) => text.toLowerCase() : (text) => text;
  const pattern = linearTimeRegexOrNull(patternWord, foldCase);
  if (pattern === null) return !BRACKET_CLASS.test(patternWord);
  return processCommandLinesOf(command).some((commandLine) => pattern.test(foldCase(commandLine)));
}

function guardKillSelfMatch(command) {
  const isKillInCall = KILL_COMMAND_WORD.test(command);
  const killArgumentTexts = new Set();
  for (const [, toolName, argumentText] of command.matchAll(PATTERN_KILL_CALL)) {
    if (toolName === "pkill" || isKillInCall) killArgumentTexts.add(argumentText);
  }
  if ([...killArgumentTexts].some((argumentText) => isSelfMatchingKill(argumentText, command))) denyPreToolUse(KILL_SELF_MATCH_REASON);
}

function teamReviewPostTexts(command, cwd) {
  const executedText = maskSingleQuotedText(maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " ")), { shouldMaskInertDoubleQuotes: true });
  const mentionsTeamReview = executedText.includes("team-review") || cwd.includes("team-review");
  if (!mentionsTeamReview || !TEAM_REVIEW_POST_CALL.test(executedText)) return [];
  const statements = topLevelStatements(command);
  const words = statements.length === 1 ? statements[0].text.match(QUOTE_AWARE_WORD) ?? [] : [];
  const postIndex = words.indexOf("post");
  const isLonePostCall = postIndex > 0 && /team-review\/cli\.ts$/.test(words[postIndex - 1]) && words.length - postIndex <= 3 && words.every((word) => INERT_WORD.test(word));
  if (!isLonePostCall) denyPreToolUse(TEAM_REVIEW_POST_SHAPE_REASON);
  const messageFilePath = path.resolve(cwd, unquotedShellWord(words.at(-1)));
  const messageText = fs.existsSync(messageFilePath) && fs.statSync(messageFilePath).isFile() ? readFileText(messageFilePath) : "";
  if (messageText.trim() === "") denyPreToolUse(TEAM_REVIEW_POST_SHAPE_REASON);
  return [messageText];
}

function slackMessageTexts(payload, toolInput, cwd) {
  if (SLACK_SEND_TOOL.test(String(payload.tool_name))) return typeof toolInput.message === "string" ? [toolInput.message] : [];
  if (payload.tool_name !== "Bash") return [];
  return teamReviewPostTexts(String(toolInput.command || ""), cwd);
}

async function approvedSlackTexts(transcriptPath) {
  const approvedTexts = [];
  if (typeof transcriptPath !== "string" || !fs.existsSync(transcriptPath)) return approvedTexts;
  let latestPromptText = "";
  let repliesBeforeLatestPrompt = [];
  let repliesSinceLatestPrompt = [];
  for await (const event of sessionEvents(transcriptPath)) {
    if (event.kind === "reply") repliesSinceLatestPrompt.push(event.text);
    if (event.kind !== "prompt" || INTERRUPTED_PROMPT.test(String(event.text ?? ""))) continue;
    latestPromptText = String(event.text ?? "");
    repliesBeforeLatestPrompt = repliesSinceLatestPrompt;
    repliesSinceLatestPrompt = [];
  }
  return [latestPromptText, ...repliesBeforeLatestPrompt];
}

function holdsWholeSpan(approvedText, messageText) {
  for (let spanStart = approvedText.indexOf(messageText); spanStart !== -1; spanStart = approvedText.indexOf(messageText, spanStart + 1)) {
    let indexBefore = spanStart - 1;
    while (indexBefore >= 0 && (approvedText[indexBefore] === " " || approvedText[indexBefore] === "\t")) indexBefore -= 1;
    let indexAfter = spanStart + messageText.length;
    while (indexAfter < approvedText.length && (approvedText[indexAfter] === " " || approvedText[indexAfter] === "\t")) indexAfter += 1;
    const opensSpan = indexBefore < 0 || SPAN_OPENING_DELIMITER.test(approvedText[indexBefore]);
    const closesSpan = indexAfter >= approvedText.length || SPAN_CLOSING_DELIMITER.test(approvedText[indexAfter]);
    if (opensSpan && closesSpan) return true;
  }
  return false;
}

function isThreadReplyApproved(messageText, [latestPromptText = "", ...shownReplies]) {
  if (SLACK_HOLD_BACK.test(latestPromptText.split(messageText).join(" "))) return false;
  if (holdsWholeSpan(latestPromptText, messageText)) return true;
  return SLACK_GO_AHEAD.test(latestPromptText) && shownReplies.some((replyText) => holdsWholeSpan(replyText, messageText));
}

async function guardSlackAgentMarker(payload, toolInput, cwd) {
  const messageTexts = slackMessageTexts(payload, toolInput, cwd).map((text) => text.trim()).filter((text) => text !== "");
  const isThreadReply = SLACK_SEND_TOOL.test(String(payload.tool_name)) && String(toolInput.thread_ts ?? "").trim() !== "";
  const textsNeedingApproval = isThreadReply ? messageTexts : messageTexts.filter((text) => !text.startsWith(AGENT_SLACK_MARKER));
  if (textsNeedingApproval.length === 0) return;
  const approvedTexts = await approvedSlackTexts(payload.transcript_path);
  const isApproved = isThreadReply
    ? (text) => isThreadReplyApproved(text, approvedTexts)
    : (text) => approvedTexts.some((approvedText) => approvedText.includes(text));
  if (textsNeedingApproval.every(isApproved)) return;
  denyPreToolUse(isThreadReply ? SLACK_THREAD_REPLY_REASON : SLACK_MARKER_REASON);
}

function isPushDryRun(argumentWords) {
  return ["--dry-run", "-n"].includes(argumentWords[0]) && argumentWords.every((word) => LITERAL_WORD.test(word) && (!word.startsWith("-") || DRY_RUN_PUSH_OPTIONS.has(word)));
}

function existingThrowawayRoots() {
  const candidateRoots = [os.tmpdir(), process.env.CLAUDE_CODE_TMPDIR].filter((root) => root && fs.existsSync(root));
  return candidateRoots.map((root) => fs.realpathSync(root));
}

function isThrowawayRepositoryPath(repositoryDirectory) {
  if (!fs.existsSync(repositoryDirectory)) return false;
  const resolvedDirectory = fs.realpathSync(repositoryDirectory);
  const isStrictlyInsideThrowawayRoot = existingThrowawayRoots().some((root) => resolvedDirectory !== root && isInsideDirectory(resolvedDirectory, root));
  const dotGitPath = path.join(resolvedDirectory, ".git");
  if (!isStrictlyInsideThrowawayRoot || !fs.existsSync(dotGitPath)) return false;
  return fs.lstatSync(dotGitPath).isDirectory() && !fs.existsSync(path.join(dotGitPath, "commondir"));
}

function isThrowawayGitCall(words) {
  const directoryPaths = [];
  let wordIndex = 1;
  for (; ["-C", "-c"].includes(words[wordIndex]); wordIndex += 2) {
    const optionValue = words[wordIndex + 1] ?? "";
    if (words[wordIndex] === "-C" && ABSOLUTE_LITERAL_PATH.test(optionValue)) {
      directoryPaths.push(optionValue);
      continue;
    }
    if (words[wordIndex] === "-c" && LITERAL_WORD.test(optionValue) && !/^alias\./i.test(optionValue)) continue;
    return false;
  }
  const [subcommand, ...argumentWords] = words.slice(wordIndex);
  if (subcommand === "push") return wordIndex === 1 && isPushDryRun(argumentWords);
  return subcommand === "commit" && directoryPaths.length > 0 && isThrowawayRepositoryPath(path.resolve(...directoryPaths));
}

function isEveryCommitOrPushThrowaway(command) {
  const wordsOfEachStatement = topLevelStatements(command).map((statement) => statement.text.match(QUOTE_AWARE_WORD) ?? []);
  return wordsOfEachStatement.every((words) => words[0] === "git" && words.every((word) => INERT_WORD.test(word)) && isThrowawayGitCall(words));
}

function ghApiMethodOf(words) {
  const methodFlagIndex = words.findIndex((word) => GH_API_METHOD_FLAG.test(word));
  if (methodFlagIndex === -1) return words.some((word) => GH_API_WRITE_FLAG.test(word)) ? "POST" : "GET";
  const attachedMethod = words[methodFlagIndex].match(GH_API_METHOD_FLAG)[1];
  return (attachedMethod || words[methodFlagIndex + 1] || "").replace(/['"]/g, "").toUpperCase();
}

function ghCallMayPostProse(argumentText) {
  const words = ghCallWords(argumentText);
  const positionalWords = [];
  for (let index = 0; index < words.length; index += 1) {
    if (GH_GLOBAL_OPTION_TAKING_VALUE.test(words[index]) && positionalWords.length === 0) {
      index += 1;
      continue;
    }
    if (words[index].startsWith("-") && positionalWords.length === 0 && !GH_PROSELESS_COMMANDS.has(words[index])) continue;
    positionalWords.push(words[index]);
  }
  const [command = "", action = ""] = positionalWords;
  if (command === "" || GH_PROSELESS_COMMANDS.has(command)) return false;
  if (command === "api") return ghApiMethodOf(words) !== "GET";
  return !GH_PROSELESS_ACTIONS_BY_COMMAND.get(command)?.has(action);
}

function ghCallWords(argumentText) {
  return (argumentText.match(QUOTE_AWARE_WORD) ?? []).map((word) => word.replace(/^['"]|['"]$/g, ""));
}

function ghPositionalWords(words) {
  const positionalWords = [];
  for (let index = 0; index < words.length; index += 1) {
    if (GH_GLOBAL_OPTION_TAKING_VALUE.test(words[index]) && positionalWords.length === 0) {
      index += 1;
      continue;
    }
    if (words[index].startsWith("-")) continue;
    positionalWords.push(words[index]);
  }
  return positionalWords;
}

function namedBodyFiles(argumentText) {
  const words = ghCallWords(argumentText);
  const filePaths = [];
  for (let index = 0; index < words.length; index += 1) {
    const fieldFile = words[index].match(GH_FIELD_FILE_VALUE);
    if (fieldFile) filePaths.push(fieldFile[1]);
    const nextWord = words[index + 1] ?? "";
    if (GH_BODY_FILE_FLAG.test(words[index]) && nextWord !== "" && !nextWord.includes("=")) filePaths.push(nextWord);
    if (/^--(?:body-file|input)=/.test(words[index])) filePaths.push(words[index].slice(words[index].indexOf("=") + 1));
  }
  return filePaths;
}

function readFileText(filePath) {
  try {
    return fs.readFileSync(filePath, "utf8");
  } catch {
    return "";
  }
}

function ghCallPostsComment(argumentText, cwd) {
  const words = ghCallWords(argumentText);
  const positionalWords = ghPositionalWords(words);
  const [command = "", action = ""] = positionalWords;
  const hasBodyFlag = words.some((word) => /^(?:-b|--body|--body-file|-F)(?:=|$)/.test(word) || /^-b\S/.test(word));
  if (command === "pr" && action === "comment") return true;
  if (command === "pr" && action === "review") return hasBodyFlag;
  if (command === "pr" && (action === "close" || action === "reopen")) return words.some((word) => /^(?:-c|--comment)(?:=|$)/.test(word));
  if (command !== "api" || !GH_BODY_WRITE_METHODS.has(ghApiMethodOf(words))) return false;
  const apiWords = positionalWords.slice(1);
  if (!apiWords.includes("graphql")) return apiWords.some((word) => GH_COMMENT_API_PATH.test(word));
  const queryFileText = namedBodyFiles(argumentText).map((filePath) => readFileText(path.resolve(cwd, filePath))).join("\n");
  return GH_COMMENT_MUTATION.test(argumentText) || GH_COMMENT_MUTATION.test(queryFileText);
}

function bodyFileCandidates(bodyFileWord, writeScanCallIndex, writeScanCommand, valueByName, cwd) {
  const expandedWord = expandAssignedVariables(bodyFileWord, valueByName);
  const isFolderKnown = writeScanCallIndex !== null && !UNPARSED_DIRECTORY_CHANGE.test(writeScanCommand);
  const folders = isFolderKnown ? candidateFoldersAt(writeScanCallIndex, writeScanCommand, topLevelStatements(writeScanCommand), valueByName, cwd) : null;
  if (folders === null && !expandedWord.startsWith("/")) return null;
  const candidatePaths = (folders ?? [cwd]).map((folder) => resolveShellPath(expandedWord, folder));
  return candidatePaths.includes(null) ? null : candidatePaths;
}

function commentCallFooterState(argumentText, callSegment, writeScanCallIndex, command, scannedCommand, cwd) {
  if (callSegment.includes(AGENT_FOOTER_TEXT)) return "footered";
  const bodyFiles = namedBodyFiles(argumentText);
  if (bodyFiles.includes("-")) return withoutShellComments(command).includes(AGENT_FOOTER_TEXT) ? "footered" : "missing";
  if (bodyFiles.length === 0) return "missing";
  const writeScanCommand = maskQuotedTextForWriteScan(scannedCommand);
  const valueByName = provenVariableValues(scannedCommand);
  const candidatePathsByFile = bodyFiles.map((bodyFileWord) => bodyFileCandidates(bodyFileWord, writeScanCallIndex, writeScanCommand, valueByName, cwd));
  if (candidatePathsByFile.includes(null)) return "unresolved";
  const { targets: writtenPaths } = bashWriteTargets(command, cwd);
  if (candidatePathsByFile.flat().some((filePath) => writtenPaths.includes(filePath))) return "written-first";
  const isEveryFileFootered = candidatePathsByFile.flat().every((filePath) => readFileText(filePath).includes(AGENT_FOOTER_TEXT));
  return isEveryFileFootered ? "footered" : "missing";
}

function guardCommentFooter(command, cwd) {
  const scannedCommand = withoutShellComments(maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " ")));
  const ghCalls = [...scannedCommand.matchAll(GH_CALL)];
  const writeScanCalls = [...maskQuotedTextForWriteScan(scannedCommand).matchAll(GH_CALL)];
  const isCallOrderShared = writeScanCalls.length === ghCalls.length;
  const footerStates = ghCalls.map((match, callIndex) => {
    if (!ghCallPostsComment(match[1], cwd)) return "footered";
    const callSegment = scannedCommand.slice(match.index, ghCalls[callIndex + 1]?.index ?? scannedCommand.length);
    const writeScanCallIndex = isCallOrderShared ? writeScanCalls[callIndex].index : null;
    return commentCallFooterState(match[1], callSegment, writeScanCallIndex, command, scannedCommand, cwd);
  });
  if (footerStates.includes("written-first")) denyPreToolUse(WRITTEN_FIRST_BODY_FILE_REASON);
  if (footerStates.includes("missing")) denyPreToolUse(FOOTER_REASON);
  if (footerStates.includes("unresolved")) denyPreToolUse(UNRESOLVED_BODY_FILE_REASON);
}

function executedGhArgumentTexts(command) {
  const scannedCommand = maskSingleQuotedText(maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " ")));
  return [...scannedCommand.matchAll(GH_CALL)].map((match) => match[1]);
}

function substitutedGhArgumentTexts(argumentText) {
  const substitutedTexts = argumentText.replace(/\\./g, "_").split(/\$\(|`/).slice(1);
  return substitutedTexts.flatMap((substitutedText) => [...substitutedText.matchAll(GH_CALL)].map((match) => match[1]));
}

function ghApiEndpointOf(words) {
  const apiIndex = words.indexOf("api");
  for (let index = apiIndex + 1; index < words.length; index += 1) {
    if (GH_API_OPTION_TAKING_VALUE.test(words[index])) {
      index += 1;
      continue;
    }
    if (!words[index].startsWith("-")) return words[index].split("?")[0];
  }
  return "";
}

function graphqlMutationsAreAllComments(argumentText, cwd) {
  const queryFileText = namedBodyFiles(argumentText).map((filePath) => readFileText(path.resolve(cwd, filePath))).join("\n");
  const documentText = `${argumentText}\n${queryFileText}`.replace(/\b(?:mutation|query)\s+[A-Za-z_]\w*/g, "");
  const calledFieldNames = [...documentText.matchAll(/\b([A-Za-z_]\w*)\s*\(/g)].map((match) => match[1]);
  return calledFieldNames.length > 0 && calledFieldNames.every((fieldName) => GH_COMMENT_MUTATION_NAME.test(fieldName));
}

function ghCallPostsOnlyComments(argumentText, cwd) {
  if (!ghCallPostsComment(argumentText, cwd)) return false;
  const words = ghCallWords(argumentText);
  if (ghPositionalWords(words)[0] !== "api") return true;
  const endpoint = ghApiEndpointOf(words);
  if (endpoint === "graphql") return graphqlMutationsAreAllComments(argumentText, cwd);
  return GH_COMMENT_API_PATH.test(endpoint);
}

async function guardProsePost(command, transcriptPath, cwd) {
  if (!executedGhArgumentTexts(command).some(ghCallMayPostProse)) return;
  if (!fs.existsSync(transcriptPath)) return;
  if (await hasSkillRunInSession(transcriptPath, "writing-in-voice")) return;
  const unmaskedCalls = [...maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " ")).matchAll(GH_CALL)].map((match) => match[1]);
  const substitutedCalls = executedGhArgumentTexts(command).flatMap(substitutedGhArgumentTexts);
  const unmaskedProseCalls = [...unmaskedCalls, ...substitutedCalls].filter(ghCallMayPostProse);
  const isCommentOnly = unmaskedProseCalls.length > 0 && unmaskedProseCalls.every((argumentText) => ghCallPostsOnlyComments(argumentText, cwd));
  if (!isCommentOnly) denyPreToolUse(VOICE_REASON);
  if (await hasSkillRunInSession(transcriptPath, "writing-as-agent")) return;
  denyPreToolUse(AGENT_VOICE_REASON);
}

function ghCallCreatesPullRequest(argumentText) {
  const words = ghCallWords(argumentText);
  const positionalWords = words.filter((word, index) => !word.startsWith("-") && !GH_GLOBAL_OPTION_TAKING_VALUE.test(words[index - 1] ?? ""));
  const [command, action] = positionalWords;
  if (command === "pr") return GH_PR_CREATE_ACTIONS.has(action);
  return command === "api" && ghApiMethodOf(words) === "POST" && words.some((word) => GH_PULLS_COLLECTION_PATH.test(word));
}

async function guardRawPullRequestCreate(command, transcriptPath) {
  if (!executedGhArgumentTexts(command).some(ghCallCreatesPullRequest)) return;
  if (fs.existsSync(transcriptPath) && (await hasSkillRunSinceLastPrompt(transcriptPath, ["opening-prs"]))) return;
  denyPreToolUse(RAW_PR_CREATE_REASON);
}

function gitProbeSucceeds(repositoryDirectory, gitArguments) {
  const gitProbe = spawnSync("git", ["-C", repositoryDirectory, ...gitArguments], { timeout: 2000, killSignal: "SIGKILL", stdio: "ignore" });
  return gitProbe.status === 0;
}

function hasMergeInProgress(repositoryDirectory) {
  const hasMergeHead = gitProbeSucceeds(repositoryDirectory, ["rev-parse", "--verify", "--quiet", "MERGE_HEAD^{commit}"]);
  return hasMergeHead && !gitProbeSucceeds(repositoryDirectory, ["merge-base", "--is-ancestor", "MERGE_HEAD", "HEAD"]);
}

function isPlainCommitConcludingMerge(words) {
  if (words[0] !== "git" || words[1] !== "commit") return false;
  for (let index = 2; index < words.length; index += 1) {
    if (MERGE_CONCLUSION_FLAGS.has(words[index])) continue;
    if (words[index] !== "-m" || !INERT_WORD.test(words[index + 1] ?? "")) return false;
    index += 1;
  }
  return true;
}

function isMergeConclusion(command, repositoryDirectory) {
  const statements = topLevelStatements(command);
  if (statements.length !== 1) return false;
  return isPlainCommitConcludingMerge(statements[0].text.match(QUOTE_AWARE_WORD) ?? []) && hasMergeInProgress(repositoryDirectory);
}

async function guardRawCommit(command, transcriptPath, cwd) {
  const executedText = maskSingleQuotedText(maskLiteralHeredocBodies(command), { shouldMaskInertDoubleQuotes: true });
  if (!GIT_COMMIT_OR_PUSH.test(executedText)) return;
  if (isEveryCommitOrPushThrowaway(command)) return;
  const hasLandingRun = fs.existsSync(transcriptPath) && (await hasSkillRunSinceLastPrompt(transcriptPath, LANDING_SKILLS));
  if (!hasLandingRun && !isMergeConclusion(command, cwd)) denyPreToolUse(RAW_COMMIT_REASON);
  const executedTextOutsideQuotes = maskQuotedTextForWriteScan(maskLiteralHeredocBodies(command))
    .replace(/(["'])([^"']*)\1/g, (quotedWord, quote, quotedText) => (/[;&|]/.test(quotedText) ? '""' : quotedWord));
  if (GIT_HOOK_BYPASS.test(executedTextOutsideQuotes) || HOOKS_DISABLED_SETTING.test(executedTextOutsideQuotes)) denyPreToolUse(HOOK_BYPASS_REASON);
}

function isSpecGatedPath(filePath) {
  const claudeDirectory = path.join(os.homedir(), ".claude");
  if (!path.isAbsolute(filePath) || isInsideDirectory(filePath, claudeDirectory)) return false;
  return isInsideGitWorktree(filePath);
}

function isDesignSpecFile(filePath) {
  return isInsideDirectory(filePath, specsDirectory()) && filePath.endsWith(".json") && !filePath.endsWith(".intent.json");
}

function writtenFilePaths(event, sessionDirectory) {
  if (event.kind !== "toolUse") return [];
  if (EDIT_TOOLS.has(event.name)) return [String(event.input?.file_path || "")];
  if (event.name === "Bash") return bashWriteTargets(String(event.input?.command || "").replace(/\$\{HOME\}|\$HOME\b/g, os.homedir()), sessionDirectory).targets;
  return [];
}

async function specPathsWrittenInOpenSpecifyingRun(transcriptPath, sessionDirectory) {
  let specPaths = new Set();
  let isSpecifyingOpen = false;
  for await (const event of sessionEvents(transcriptPath)) {
    if (isSkillRun(event, "specifying")) {
      isSpecifyingOpen = true;
      specPaths = new Set();
    }
    if (SKILLS_ENDING_SPECIFYING.some((skillName) => isSkillRun(event, skillName))) isSpecifyingOpen = false;
    if (!isSpecifyingOpen) continue;
    for (const filePath of writtenFilePaths(event, sessionDirectory)) {
      if (isDesignSpecFile(filePath)) specPaths.add(filePath);
    }
  }
  return isSpecifyingOpen ? [...specPaths] : [];
}

function readSpec(specPath) {
  try {
    return JSON.parse(fs.readFileSync(specPath, "utf8")) ?? {};
  } catch {
    return {};
  }
}

function nextSubskill(spec) {
  const hasOpenBranch = Array.isArray(spec.nodes) && spec.nodes.some((node) => node?.kind === "branch");
  if (spec.status === "sketch" && !hasOpenBranch) return "design.md";
  return NEXT_SUBSKILL_BY_STATUS[spec.status];
}

function unchallengedSpec(specPaths) {
  for (const specPath of specPaths) {
    const spec = readSpec(specPath);
    if (Object.hasOwn(NEXT_SUBSKILL_BY_STATUS, spec.status)) return { specPath, status: spec.status, subskill: nextSubskill(spec) };
  }
  return null;
}

function isGitIgnored(filePath) {
  if (path.basename(filePath) === UNRESOLVED_TARGET_NAME) return false;
  const ignoreProbe = spawnSync("git", ["-C", nearestExistingDirectory(filePath), "check-ignore", "-q", filePath], { timeout: 2000, killSignal: "SIGKILL" });
  return ignoreProbe.status === 0;
}

function unchallengedSpecReason({ specPath, status, subskill }) {
  return `${SPEC_GATE_MARKER} Design spec ${specPath} is at ${status}, and this session's /specifying run must reach challenged before it edits the repo. ` +
    `Run subskills/${subskill} of /specifying next, or archive the spec abandoned with archive.ts. Git-ignored files, such as a mockup harness, stay editable.`;
}

async function denyUnlessSpecGateCleared(transcriptPath, editedPaths, sessionDirectory, hasUnresolvableTarget = false) {
  const specGateReason = await specGateDenialReason(transcriptPath, specsDirectory());
  if (specGateReason) denyPreToolUse(specGateReason);
  if (!hasUnresolvableTarget && editedPaths.every(isGitIgnored)) return;
  const pendingSpec = unchallengedSpec(await specPathsWrittenInOpenSpecifyingRun(transcriptPath, sessionDirectory));
  if (pendingSpec) denyPreToolUse(unchallengedSpecReason(pendingSpec));
}

function resolveShellPath(word, baseDirectory) {
  const unquotedWord = word.replace(/^(['"])(.*)\1$/, "$2");
  if (unquotedWord === "" || UNRESOLVABLE_PATH_CHARACTERS.test(unquotedWord)) return null;
  if (unquotedWord === "~" || unquotedWord.startsWith("~/")) return path.join(os.homedir(), unquotedWord.slice(1));
  if (unquotedWord.startsWith("~")) return null;
  return path.resolve(baseDirectory, unquotedWord);
}

function editedFileWords(commandName, argumentWords, namesExistingPath) {
  if (commandName === "tee") return argumentWords.filter((word) => !word.startsWith("-"));
  const isInPlace = argumentWords.some((word) => IN_PLACE_FLAG.test(word));
  if (!isInPlace) return [];
  const positionalWords = [];
  let hasInlineScript = false;
  let hasEmptyBackupSuffix = false;
  for (let index = 0; index < argumentWords.length; index += 1) {
    const word = argumentWords[index];
    if (ATTACHED_SCRIPT_FLAG.test(word)) {
      hasInlineScript = true;
      continue;
    }
    if (SCRIPT_TAKING_FLAG.test(word) || (INLINE_SCRIPT_FLAG.test(word) && !word.includes("i"))) {
      hasInlineScript = true;
      index += 1;
      continue;
    }
    if (SUFFIX_TAKING_IN_PLACE_FLAG.test(word) && argumentWords[index + 1] === EMPTY_SINGLE_QUOTED_WORD) {
      hasEmptyBackupSuffix = true;
      index += 1;
      continue;
    }
    if (!word.startsWith("-")) positionalWords.push(word);
  }
  const isScriptSlotAnExistingPath = hasEmptyBackupSuffix && positionalWords.length > 0 && namesExistingPath(positionalWords[0]);
  const fileWords = hasInlineScript || isScriptSlotAnExistingPath ? positionalWords : positionalWords.slice(1);
  return fileWords.length > 0 ? fileWords : [""];
}

function closingQuoteIndex(command, openingIndex) {
  const quote = command[openingIndex];
  for (let index = openingIndex + 1; index < command.length; index += 1) {
    if (quote === '"' && command[index] === "\\") {
      index += 1;
      continue;
    }
    if (command[index] === quote) return index;
  }
  return -1;
}

function maskedQuotedWord(quotedText, quotedWord, isRunByShell) {
  if (isRunByShell) return `;${maskQuotedTextForWriteScan(quotedText)};`;
  if (/\s/.test(quotedText)) return '""';
  const isLiteralText = quotedWord.startsWith("'") || !/\$\(|`/.test(quotedText);
  return isLiteralText ? quotedWord.replace(/[<>]/g, "_") : quotedWord;
}

function ansiCQuoteClosingIndex(command, openingIndex) {
  for (let index = openingIndex + 1; index < command.length; index += 1) {
    if (command[index] === "\\") {
      index += 1;
      continue;
    }
    if (command[index] === "'") return index;
  }
  return -1;
}

function withoutShellComments(command) {
  let uncommentedCommand = "";
  let index = 0;
  while (index < command.length) {
    const character = command[index];
    if (character === "\\") {
      uncommentedCommand += command.slice(index, index + 2);
      index += 2;
      continue;
    }
    if (character === "'" || character === '"') {
      const isAnsiCQuote = character === "'" && command[index - 1] === "$";
      const closingIndex = isAnsiCQuote ? ansiCQuoteClosingIndex(command, index) : closingQuoteIndex(command, index);
      if (closingIndex === -1) return uncommentedCommand + command.slice(index);
      uncommentedCommand += command.slice(index, closingIndex + 1);
      index = closingIndex + 1;
      continue;
    }
    const isWordStart = index === 0 || /[\s;&|(]/.test(command[index - 1]);
    if (character === "#" && isWordStart) {
      const lineEndIndex = command.indexOf("\n", index);
      index = lineEndIndex === -1 ? command.length : lineEndIndex;
      continue;
    }
    uncommentedCommand += character;
    index += 1;
  }
  return uncommentedCommand;
}

function maskQuotedTextForWriteScan(rawCommand) {
  const command = withoutShellComments(rawCommand);
  let maskedCommand = "";
  let index = 0;
  while (index < command.length) {
    const character = command[index];
    if (character === "\\") {
      maskedCommand += command.slice(index, index + 2);
      index += 2;
      continue;
    }
    if (character !== "'" && character !== '"') {
      maskedCommand += character;
      index += 1;
      continue;
    }
    const closingIndex = closingQuoteIndex(command, index);
    if (closingIndex === -1) return maskedCommand + command.slice(index);
    const quotedText = command.slice(index + 1, closingIndex);
    maskedCommand += maskedQuotedWord(quotedText, command.slice(index, closingIndex + 1), SHELL_RUNS_NEXT_WORD.test(maskedCommand));
    index = closingIndex + 1;
  }
  return maskedCommand;
}

function expandAssignedVariables(word, valueByName) {
  if (word.startsWith("'")) return word;
  return word.replace(VARIABLE_REFERENCE, (reference, bracedName, bareName) => valueByName.get(bracedName ?? bareName) ?? reference);
}

function topLevelStatements(command) {
  const statements = [];
  let statementStart = 0;
  let separatorBefore = "";
  let index = 0;
  while (index < command.length) {
    const character = command[index];
    if (character === "\\") {
      index += 2;
      continue;
    }
    if (character === "'" || character === '"') {
      const closingIndex = closingQuoteIndex(command, index);
      index = closingIndex === -1 ? command.length : closingIndex + 1;
      continue;
    }
    const separator = command.slice(index).match(STATEMENT_SEPARATOR)?.[0];
    if (!separator) {
      index += 1;
      continue;
    }
    statements.push({ text: command.slice(statementStart, index).trim(), offset: statementStart, end: index, separatorBefore, separatorAfter: separator });
    separatorBefore = separator;
    index += separator.length;
    statementStart = index;
  }
  statements.push({ text: command.slice(statementStart).trim(), offset: statementStart, end: command.length, separatorBefore, separatorAfter: "" });
  return statements;
}

function assignedValueOf(rawValue, valueByName) {
  if (/^'[^']*'$/.test(rawValue)) return rawValue.slice(1, -1);
  const doubleQuoted = rawValue.match(/^"([^"]*)"$/);
  const unquotedValue = doubleQuoted ? doubleQuoted[1] : rawValue;
  if (!doubleQuoted && /['"]/.test(rawValue)) return null;
  return expandAssignedVariables(unquotedValue, valueByName);
}

function isRunUnconditionallyInThisShell(statements, index) {
  const { separatorBefore, separatorAfter } = statements[index];
  if (["|", "&"].includes(separatorAfter)) return false;
  if (["", ";", "\n"].includes(separatorBefore)) return true;
  const isGuardingEveryLaterStatement = statements.slice(index).every((statement) => ["&&", "|", ""].includes(statement.separatorAfter));
  return separatorBefore === "&&" && isGuardingEveryLaterStatement;
}

function mayRebindVariable(command, name) {
  const commandWithoutQuoting = command.replace(/['"\\]/g, "");
  return SHELL_NAME_BINDING.test(command) || new RegExp(String.raw`(?<![$\w{])${name}(?!\w)`).test(commandWithoutQuoting);
}

function mktempDirectory(command) {
  return mayRebindVariable(command, "TMPDIR") ? null : process.env.TMPDIR || "/tmp";
}

function seededTemporaryValues(command) {
  const valueByName = new Map();
  for (const name of SESSION_TEMPORARY_VARIABLES) {
    const isReassigned = mayRebindVariable(command, name);
    const environmentValue = process.env[name];
    if (!isReassigned && environmentValue && path.isAbsolute(environmentValue)) valueByName.set(name, environmentValue);
  }
  return valueByName;
}

function firstControlKeywordIndex(command) {
  const controlMatch = CONDITIONAL_OR_SUBSHELL_CODE.exec(command);
  if (!controlMatch) return command.length;
  const hasLeadingSeparator = controlMatch[0].length > 1 && /^[\s;&|]/.test(controlMatch[0]);
  return controlMatch.index + (hasLeadingSeparator ? 1 : 0);
}

function provenVariableValues(command) {
  const bareWordCount = (name) => command.match(new RegExp(String.raw`(?<![$\w{])${name}(?!\w)`, "g")).length;
  const firstReferenceOffset = (name) => command.search(new RegExp(String.raw`\$\{?${name}(?!\w)`));
  if (RUNTIME_REBINDING.test(command.replace(TEXT_TOOL_PATTERN_ARGUMENT, "''"))) return new Map();
  const valueByName = seededTemporaryValues(command);
  const statements = topLevelStatements(command);
  const controlKeywordIndex = firstControlKeywordIndex(command);
  const isCompleteBeforeControl = (index) => (statements[index + 1]?.offset ?? command.length) <= controlKeywordIndex;
  for (const [index, statement] of statements.entries()) {
    if (!isCompleteBeforeControl(index)) break;
    const mktempAssignment = statement.text.match(MKTEMP_ASSIGNMENT);
    const assignment = mktempAssignment ?? statement.text.match(PLAIN_ASSIGNMENT);
    if (!assignment || !isRunUnconditionallyInThisShell(statements, index)) continue;
    const [, name, rawValue] = assignment;
    const referenceOffset = firstReferenceOffset(name);
    const isAssignedOnceBeforeUse = bareWordCount(name) === 1 && (referenceOffset === -1 || referenceOffset > statement.offset);
    const mktempRoot = mktempAssignment ? mktempDirectory(command) : null;
    const assignedValue = mktempAssignment ? mktempRoot && path.join(mktempRoot, UNRESOLVED_TARGET_NAME) : assignedValueOf(rawValue, valueByName);
    const value = isAssignedOnceBeforeUse ? assignedValue : null;
    if (value !== null && !value.includes("$")) valueByName.set(name, value);
  }
  return valueByName;
}

function foldersAfterDirectoryChanges(directoryWords, sessionDirectory, isFolderKeptOnFailure, isCdpathSearched) {
  let folders = [sessionDirectory];
  for (const directoryWord of directoryWords) {
    if (directoryWord === undefined || DIRECTORY_STACK_OR_OPTION_WORD.test(directoryWord)) return null;
    if (isCdpathSearched && CDPATH_SEARCHED_WORD.test(directoryWord)) return null;
    const changedFolders = folders.map((folder) => resolveShellPath(directoryWord, folder));
    if (changedFolders.includes(null)) return null;
    folders = [...new Set(isFolderKeptOnFailure ? [...folders, ...changedFolders] : changedFolders)];
    if (folders.length > MAX_CANDIDATE_FOLDERS) return null;
  }
  return folders;
}

function candidateFoldersAt(writeIndex, scannedCommand, statements, valueByName, sessionDirectory) {
  const controlKeywordIndex = firstControlKeywordIndex(scannedCommand);
  const isCdpathSearched = Boolean(process.env.CDPATH) || /\bCDPATH\b/.test(scannedCommand);
  const earlierStatements = statements.filter((statement) => statement.end <= writeIndex);
  const leadingDirectoryWordOf = (statement) => statement.text.match(LEADING_DIRECTORY_CHANGE);
  const directoryChangesBeforeWrite = [...scannedCommand.matchAll(DIRECTORY_CHANGE)].filter((directoryChange) => directoryChange.index < writeIndex);
  const leadingDirectoryChanges = earlierStatements.filter(leadingDirectoryWordOf);
  const isPlainCommand = controlKeywordIndex > writeIndex && !COMMAND_SUBSTITUTION.test(scannedCommand.slice(0, writeIndex));
  const isEveryDirectoryChangeLeading = directoryChangesBeforeWrite.length === leadingDirectoryChanges.length;
  const firstDirectoryChangeIndex = earlierStatements.findIndex(leadingDirectoryWordOf);
  const statementsSinceFirstDirectoryChange = firstDirectoryChangeIndex === -1 ? [] : earlierStatements.slice(firstDirectoryChangeIndex);
  const runsOnlyAfterEarlierSuccess = statementsSinceFirstDirectoryChange.every((statement) => ["&&", "|"].includes(statement.separatorAfter));
  const changesDirectoryOnlyThroughAndChain = leadingDirectoryChanges.every((statement) => statement.separatorAfter === "&&" && UNCONDITIONAL_SEPARATORS.has(statement.separatorBefore));
  if (isPlainCommand && isEveryDirectoryChangeLeading && runsOnlyAfterEarlierSuccess && changesDirectoryOnlyThroughAndChain) {
    const directoryWords = leadingDirectoryChanges.map((statement) => expandAssignedVariables(leadingDirectoryWordOf(statement)[1], valueByName));
    return foldersAfterDirectoryChanges(directoryWords, sessionDirectory, false, isCdpathSearched);
  }
  const directoryWords = directoryChangesBeforeWrite.map((directoryChange) => directoryChange[1] && expandAssignedVariables(directoryChange[1], directoryChange.index < controlKeywordIndex ? valueByName : new Map()));
  return foldersAfterDirectoryChanges(directoryWords, sessionDirectory, true, isCdpathSearched);
}

function bashWriteTargets(command, sessionDirectory) {
  const commandWithoutLiteralHeredocs = withoutShellComments(maskLiteralHeredocBodies(command));
  const scannedCommand = maskQuotedTextForWriteScan(commandWithoutLiteralHeredocs);
  const valueByName = provenVariableValues(commandWithoutLiteralHeredocs);
  const statements = topLevelStatements(scannedCommand);
  const targets = [];
  let hasUnresolvableTarget = false;
  const targetsOf = (word, writeIndex) => {
    const expandedWord = expandAssignedVariables(word, valueByName);
    const folders = candidateFoldersAt(writeIndex, scannedCommand, statements, valueByName, sessionDirectory);
    const resolvedTargets = (folders ?? [sessionDirectory]).map((folder) => resolveShellPath(expandedWord, folder));
    const isRelativeToUnknownFolder = folders === null && !/^['"]?[/~]/.test(expandedWord);
    if (resolvedTargets.includes(null) || isRelativeToUnknownFolder) hasUnresolvableTarget = true;
    return resolvedTargets.filter(Boolean);
  };
  for (const redirect of scannedCommand.matchAll(OUTPUT_REDIRECT)) targets.push(...targetsOf(redirect[1], redirect.index));
  for (const writingCommand of [...scannedCommand.matchAll(FILE_WRITING_COMMAND), ...scannedCommand.matchAll(FIND_EXEC_EDIT)]) {
    const [, commandName, argumentText] = writingCommand;
    if (commandName === "patch" || commandName.startsWith("git")) {
      targets.push(...targetsOf(UNRESOLVED_TARGET_NAME, writingCommand.index));
      continue;
    }
    const argumentWords = argumentText.split(/[<>]/)[0].match(QUOTE_AWARE_WORD) ?? [];
    const folders = candidateFoldersAt(writingCommand.index, scannedCommand, statements, valueByName, sessionDirectory) ?? [sessionDirectory];
    const namesExistingPath = (candidate) => folders.some((folder) => {
      const resolvedTarget = resolveShellPath(expandAssignedVariables(candidate, valueByName), folder);
      return resolvedTarget !== null && fs.existsSync(resolvedTarget);
    });
    for (const word of editedFileWords(commandName, argumentWords, namesExistingPath)) targets.push(...targetsOf(word, writingCommand.index));
  }
  return { targets: [...new Set(targets)].filter((target) => !isInsideDirectory(target, "/dev")), hasUnresolvableTarget };
}

async function guardSpecFirstForBash(command, sessionDirectory, transcriptPath) {
  const { targets, hasUnresolvableTarget } = bashWriteTargets(command, sessionDirectory);
  const gatedTargets = targets.filter(isSpecGatedPath);
  if (gatedTargets.length === 0 && !hasUnresolvableTarget) return;
  await denyUnlessSpecGateCleared(transcriptPath, gatedTargets, sessionDirectory, hasUnresolvableTarget);
}

const COMMAND_END = String.raw`(?=\s|$|[;&|)'"])`;
const OPTION_WORDS = String.raw`(?:\s+-\S+(?:\s+[^-\s;&|]\S*)?)*`;
const LONG_COMMANDS = [
  String.raw`(?:\S*/)?run-all\.sh`,
  String.raw`(?:\S*/)?script/bootstrap`,
  String.raw`(?:\S*/)?dot(?!\s+(?:status|-h|--help)\b)${COMMAND_END}`,
  String.raw`(?:npm|pnpm|yarn|bun)${OPTION_WORDS}\s+(?:install|i|ci|add|it|cit|install-clean|install-test)${COMMAND_END}`,
  String.raw`yarn(?:\s+-\S+)*(?=\s*(?:$|[;&|)'"]))`,
  String.raw`apt(?:-get)?${OPTION_WORDS}\s+install\b`,
  String.raw`brew${OPTION_WORDS}\s+(?:install|bundle)\b`,
];
const FOREGROUND_LONG_COMMAND = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}['"\\]*(?:(?:ba|z|da)?sh(?:\s+-\S+)*\s+)?['"\\]*(?:${LONG_COMMANDS.join("|")})`, "m");
const BACKGROUND_TASKS_DISABLED_VARIABLES = ["CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "CLAUDE_CODE_SIMPLE"];

function guardForegroundBuild(toolInput) {
  if (toolInput.run_in_background === true) return;
  if (BACKGROUND_TASKS_DISABLED_VARIABLES.some((variableName) => /^(?:1|true|yes)$/i.test(process.env[variableName] ?? ""))) return;
  const scannedCommand = maskSingleQuotedText(maskLiteralHeredocBodies(String(toolInput.command || "").replace(/\\\r?\n/g, " ")));
  const longCommand = FOREGROUND_LONG_COMMAND.exec(scannedCommand);
  if (!longCommand) return;
  denyPreToolUse(
    `This runs \`${longCommand[0].trim()}\` in the foreground, which blocks the loop for minutes. ` +
    "<execution> requires builds, full suites, installs, and converges never to hold the loop past a short wait; rerun the same command in the background (run_in_background: true, or WaitMsBeforeAsync of 10000 or less) and wait for its completion notification.",
  );
}

const PROTECTED_ENV_BASENAME = /^\.env(?:\..+)?$/i;
const SAFE_ENV_TEMPLATE_SUFFIX = /\.(?:example|sample|template|dist)$/i;
const SHELL_ENV_READ_COMMANDS = new Set([
  "cat", "head", "tail", "less", "more", "sed", "awk", "grep", "rg", "egrep", "fgrep",
  "cut", "bat", "nl", "od", "xxd", "strings", "base64", "source", ".",
]);
const GIT_GLOBAL_VALUE_OPTIONS = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--super-prefix", "--config-env"]);
const DESTRUCTIVE_GIT_ALIAS = /-c\s*['"]?alias\.[^=\s]+=\s*[^;&|\n]*\b(?:reset|restore|clean|checkout|switch)\b/i;

function isProtectedEnvBaseName(baseName) {
  return PROTECTED_ENV_BASENAME.test(baseName) && !SAFE_ENV_TEMPLATE_SUFFIX.test(baseName);
}

function isProtectedEnvFilePath(filePath, baseDirectory = "") {
  const rawPath = String(filePath || "").trim();
  if (!rawPath) return false;
  if (isProtectedEnvBaseName(path.basename(rawPath))) return true;
  const resolvedCandidate = baseDirectory && !path.isAbsolute(rawPath) ? path.resolve(baseDirectory, rawPath) : rawPath;
  try {
    if (fs.existsSync(resolvedCandidate)) {
      return isProtectedEnvBaseName(path.basename(fs.realpathSync(resolvedCandidate)));
    }
  } catch {
    return false;
  }
  return false;
}

function denyProtectedEnvRead(targetLabel) {
  denyPreToolUse(
    `Reading \`${targetLabel}\` directly is denied so secrets stay out of transcripts across Claude, Codex, and agy. ` +
    "Use an `.env.example` template, fake test values, or Glimmervoid's secrets tool instead.",
  );
}

function guardEnvFileRead(toolName, toolInput, sessionDirectory) {
  if (toolName === "Read") {
    const targetPath = String(toolInput.file_path || "");
    if (isProtectedEnvFilePath(targetPath, sessionDirectory)) denyProtectedEnvRead(path.basename(targetPath));
    return;
  }
  if (toolName === "Grep") {
    const targetPath = String(toolInput.path || "");
    if (isProtectedEnvFilePath(targetPath, sessionDirectory)) denyProtectedEnvRead(path.basename(targetPath));
  }
}

function normalizedShellWords(statementText) {
  return (statementText.match(QUOTE_AWARE_WORD) ?? []).map((word) => unquotedShellWord(word));
}

function stripCommandWrappers(words) {
  let index = 0;
  while (index < words.length) {
    const word = words[index];
    if (/^[A-Za-z_]\w*=/.test(word) || word === "command" || word === "env" || word === "exec" || word === "time" || word === "nohup") {
      index += 1;
      continue;
    }
    break;
  }
  return words.slice(index);
}

function guardBashEnvRead(command, commandDirectory) {
  const unheredocedCommand = maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " "));
  for (const statement of topLevelStatements(unheredocedCommand)) {
    const rawWords = statement.text.match(QUOTE_AWARE_WORD) ?? [];
    for (let wordIndex = 0; wordIndex < rawWords.length; wordIndex += 1) {
      const currentWord = rawWords[wordIndex];
      if (currentWord === "<" && rawWords[wordIndex + 1]) {
        const redirectedPath = unquotedShellWord(rawWords[wordIndex + 1]);
        if (isProtectedEnvFilePath(redirectedPath, commandDirectory)) denyProtectedEnvRead(path.basename(redirectedPath));
      }
      if (/^<[^<&]/.test(currentWord)) {
        const redirectedPath = unquotedShellWord(currentWord.slice(1));
        if (isProtectedEnvFilePath(redirectedPath, commandDirectory)) denyProtectedEnvRead(path.basename(redirectedPath));
      }
    }
    const words = stripCommandWrappers(normalizedShellWords(statement.text));
    if (words.length < 2) continue;
    const programName = path.basename(words[0]);
    if (!SHELL_ENV_READ_COMMANDS.has(programName)) continue;
    for (const argumentWord of words.slice(1)) {
      if (!argumentWord || argumentWord.startsWith("-")) continue;
      if (isProtectedEnvFilePath(argumentWord, commandDirectory)) denyProtectedEnvRead(path.basename(argumentWord));
    }
  }
}

function isDestructiveGitInvocation(words) {
  const trimmedWords = stripCommandWrappers(words);
  if (trimmedWords.length < 2 || path.basename(trimmedWords[0]) !== "git") return false;
  let index = 1;
  while (index < trimmedWords.length) {
    const word = trimmedWords[index];
    if (GIT_GLOBAL_VALUE_OPTIONS.has(word)) {
      index += 2;
      continue;
    }
    if (word.startsWith("-")) {
      index += 1;
      continue;
    }
    break;
  }
  const subcommand = trimmedWords[index];
  const args = trimmedWords.slice(index + 1);
  if (subcommand === "restore") return true;
  if (subcommand === "reset") return args.includes("--hard");
  if (subcommand === "clean") return !args.some((arg) => arg === "-n" || arg === "--dry-run" || /^-[A-Za-z]*n[A-Za-z]*$/.test(arg));
  if (subcommand === "switch") return args.some((arg) => arg === "-f" || arg === "--force" || arg === "--discard-changes" || /^-[A-Za-z]*f[A-Za-z]*$/.test(arg));
  if (subcommand === "checkout") {
    if (args.some((arg) => arg === "-f" || arg === "--force" || arg === "--" || /^-[A-Za-z]*f[A-Za-z]*$/.test(arg))) return true;
    const positionals = args.filter((arg) => !arg.startsWith("-"));
    if (positionals.includes(".")) return true;
    if (positionals.length >= 2 && (positionals[0] === "HEAD" || /^HEAD[~^]/.test(positionals[0]))) return true;
  }
  return false;
}

function guardDestructiveGitCommand(command) {
  const unheredocedCommand = maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " "));
  if (DESTRUCTIVE_GIT_ALIAS.test(unheredocedCommand)) {
    denyPreToolUse(
      "Inline git alias targeting a destructive git subcommand is denied across Claude, Codex, and agy. " +
      "Undo your own edit to a tracked file with `git show HEAD:./<path> > <path>`, or ask the carbon unit before discarding changes.",
    );
  }
  for (const statement of topLevelStatements(unheredocedCommand)) {
    const words = normalizedShellWords(statement.text);
    if (isDestructiveGitInvocation(words)) {
      denyPreToolUse(
        `\`${statement.text.trim()}\` discards uncommitted work irreversibly and is denied across Claude, Codex, and agy. ` +
        "Undo your own edit to a tracked file with `git show HEAD:./<path> > <path>`, or ask the carbon unit before discarding changes.",
      );
    }
  }
  const wrappedShellMatch = /\b(?:(?:ba|z|da|k)?sh)\s+(?:-\S+\s+)*-c\s+(['"])([\s\S]*?)\1/.exec(unheredocedCommand);
  if (wrappedShellMatch) {
    guardDestructiveGitCommand(wrappedShellMatch[2]);
  }
}

async function guardGlimmervoidHandOff(command, transcriptPath) {
  if (!GLIMMERVOID_SPAWN_OR_SEND.test(command)) return;
  const denial = await childTemplateHandOffDenial(command, transcriptPath);
  if (denial) denyPreToolUse(denial);
}

async function main() {
  const payload = readPayload();
  if (!payload || typeof payload !== "object") allow();
  if (payload.tool_name === "Bash" && payload.tool_input && typeof payload.tool_input === "object") guardForegroundBuild(payload.tool_input);
  const toolInput = payload.tool_input && typeof payload.tool_input === "object" ? payload.tool_input : {};
  const sessionDirectory = typeof payload.cwd === "string" && path.isAbsolute(payload.cwd) ? payload.cwd : process.cwd();
  const commandDirectory = typeof toolInput.cwd === "string" && path.isAbsolute(toolInput.cwd) ? toolInput.cwd : sessionDirectory;
  guardEnvFileRead(payload.tool_name, toolInput, sessionDirectory);
  if (payload.tool_name === "Bash") {
    const bashCommand = String(toolInput.command || "");
    guardBashEnvRead(bashCommand, commandDirectory);
    guardDestructiveGitCommand(bashCommand);
  }
  await guardSlackAgentMarker(payload, toolInput, commandDirectory);
  if (payload.agent_id) allow();
  if (typeof payload.transcript_path !== "string") allow();
  if (payload.tool_name === "Bash") await guardRawCommit(String(toolInput.command || ""), payload.transcript_path, commandDirectory);
  if (payload.tool_name === "Bash") await guardProsePost(String(toolInput.command || ""), payload.transcript_path, sessionDirectory);
  if (payload.tool_name === "Bash") await guardRawPullRequestCreate(String(toolInput.command || ""), payload.transcript_path);
  if (payload.tool_name === "Bash") await guardGlimmervoidHandOff(String(toolInput.command || ""), payload.transcript_path);
  if (payload.tool_name === "Bash") guardCommentFooter(String(toolInput.command || ""), sessionDirectory);
  if (!isAttendedMainLoopCall(payload) || !fs.existsSync(payload.transcript_path)) allow();
  if (payload.tool_name === "Bash") guardKillSelfMatch(String(toolInput.command || ""));
  if (payload.tool_name === "Bash") await guardSpecFirstForBash(String(toolInput.command || ""), sessionDirectory, payload.transcript_path);
  const gatedFilePaths = fileChangesOf(payload).map((change) => String(change.tool_input.file_path || "")).filter(isSpecGatedPath);
  if (gatedFilePaths.length > 0) await denyUnlessSpecGateCleared(payload.transcript_path, gatedFilePaths, sessionDirectory);
  if (payload.tool_name === "AskUserQuestion") await guardUpstreamQuestions(toolInput, payload.transcript_path);
  allow();
}

try {
  await main();
} catch {
  allow();
}
