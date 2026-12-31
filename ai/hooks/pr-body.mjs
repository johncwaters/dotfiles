import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { COMMAND_START, COMMAND_WRAPPERS, denyPreToolUse } from "./hook-io.mjs";
import { findRepositoryRoot, readBoundedRegularFile } from "./instruction-files.mjs";
import { simpleCommandsIn } from "./shell-commands.mjs";

export const DEFAULT_PR_WORD_BUDGET = 150;
const AGENT_REPLY_WORD_BUDGET = 60;
const AGENT_FOOTER = /Not written by a human/;
const AGENT_FOOTER_LINE = /<sub>[^<\n]{0,300}Not written by a human<\/sub>/gi;
const AGENT_REPLY_OPENER = /^[\s*_#~]*(?:@[\w-]+(?:\/[\w.-]+)?[,:]?[\s*_]+)*(?:(?:yes|yep|yeah|ok|okay)[,.!]?\s+)?(thanks?\b(?!\s+to\b)|thank you|you(?:'re|\u2019re| are| were) (?:(?:absolutely|totally|completely|quite)\s+)?(?:right|correct)|agreed|(?:good|great|nice) (?:catch|call|point|find)|fair point|makes sense|absolutely(?=[\s*_]*(?:[.,!:;]|$)))/i;
const GRAPHQL_REPLY_BODY = /\b(?:addPullRequestReviewThreadReply|addPullRequestReviewComment|addPullRequestReview|addComment|updateIssueComment|updatePullRequestReviewComment)\s*\(\s*input\s*:\s*(?:\{[^}]*?\bbody\s*:\s*(?:\\?"((?:\\.|[^"\\])*)|\$(\w+))|\$(\w+))/g;
const FILE_READING_FIELD = /^(?:-F|--field)(?:=|$)|^-F\S/;
const REVIEW_COMMENT_REPLY_ENDPOINT = /^\/?repos\/([^/\s]+\/[^/\s]+)\/pulls\/(?:\d+\/)?comments\/(\d+)\/replies\/?$/;
const REVIEW_COMMENT_EDIT_ENDPOINT = /^\/?repos\/([^/\s]+\/[^/\s]+)\/pulls\/comments\/(\d+)\/?$/;
const MENTION = /(?<![A-Za-z0-9@/.])@([A-Za-z0-9][A-Za-z0-9-]{0,38})(?![A-Za-z0-9/-])/g;
const INLINE_CODE = /`[^`\n]*`/g;
const QUOTED_LINE = /^[ \t]*>/m;
const COMMENT_ANCHOR = /#(?:issuecomment-|discussion_r|pullrequestreview-)\d+/;
const DISPLAY_TOOL = /(?:^|__)display$/;
const CONTEXT_CHARACTERS = 60;
const PULL_COMMENTS_ENDPOINT = /^\/?repos\/([^/\s]+\/[^/\s]+)\/pulls\/\d+\/comments\/?$/;
const API_HOST_PREFIX = /^https?:\/\/[^/\s]+\/(?:api\/v3\/)?/;
const GRAPHQL_THREAD_ID = /\bpullRequestReviewThreadId\s*:\s*(?:\\?"([^"\\]+)|\$(\w+))/;
const GRAPHQL_IN_REPLY_TO = /\binReplyTo\s*:/;
const OPENS_WITH_ROBOT_AS_A_TEAMMATE_AGENT = /^\s*(?:\u{1F916}|:robot(?:[-_]\w+)?:)/u;
const ENDS_WITH_AGENT_FOOTER = /<sub>[^<\n]{0,300}Not written by a human<\/sub>\s*$/i;
const PLACEHOLDER_REPO_REASON = "names its repo through a {owner}/{repo} placeholder the hook cannot expand; write repos/<owner>/<repo> literally";
const APPROVAL_GO_AHEAD = /\b(?:send|post|reply|respond|go ahead|yes|approved?|lgtm|looks good|ship it)\b/i;
const APPROVAL_HOLD_BACK = /\b(?:no|not|never|wait|hold|stop|but|instead)\b|n['’]t\b/i;
const SPAN_OPENING_DELIMITER = /[\n:>"'`“‘*_]/;
const SPAN_CLOSING_DELIMITER = /[\n"'`”’*_]/;
const INTERRUPTED_PROMPT = /^\[Request interrupted by user/;
const LINE_GLIMMERVOID_TYPED_NOT_THE_OPERATOR = /^Glimmervoid(?:: [^\n]*\bRun glimmervoid read\b| wake \S+ \()/;
const THREAD_LOOKUP_TIMEOUT_MS = 15000;

const PR_TEMPLATE_PATHS = [
  ".github/pull_request_template.md",
  ".github/PULL_REQUEST_TEMPLATE.md",
  "docs/pull_request_template.md",
  "pull_request_template.md",
];
const STATED_BUDGET = /\b(\d{2,4})\s+words\s+or\s+(?:fewer|less)\b|\baim\s+for\s+(\d{2,4})\s+words\b/i;
const SPANS_A_REVIEWER_SKIPS = [
  /<!--[\s\S]*?(?:-->|$)/g,
  /^[ \t]*(```|~~~)[^\n]*\n[\s\S]*?(?:^[ \t]*\1[ \t]*$|(?![\s\S]))/gm,
  /<details\b(?![^>]*\bopen\b)[\s\S]*?(?:<\/details>|$)/gi,
  /!\[[^\]\n]{0,500}\]\([^)\s]{0,2000}\)/g,
  /<img\b[^>\n]{0,2000}>/gi,
  /\b[a-z][\w+.-]*:\/\/\S+/gi,
];
const COUNTED_WORD = /[\p{L}\p{N}]/u;
const MAX_BODY_BYTES = 256 * 1024;

const HEREDOC = /(?<!<)<<(?!<)-?[ \t]*(['"]?)([^\s'"<>;&|()]+)\1([^\n]*\n)([\s\S]*?\n)?[ \t]*\2[ \t]*(?=\n|$)/g;
const HERE_STRING = /<<<[ \t]*(?:'([^']*)'|"((?:\\.|[^"\\])*)"|([^\s;&|]+))/;
const STDIN_FILE = /(?<![<\d])<(?![<(&])[ \t]*(['"]?)([^\s'";&|<>]+)\1/;
const GH_INVOCATION = new RegExp(String.raw`${COMMAND_START}\s*${COMMAND_WRAPPERS}['"\\]*(?:\S*/)?gh['"]?(?=\s)`, "gm");
const GH_WORD_AT_END = /(?:\S*\/)?gh['"]?$/;
const PR_BODY_ACTIONS = new Set(["create", "new", "edit", "comment", "review"]);
const PR_REPLY_ACTIONS = new Set(["comment", "review"]);
const GH_OPTIONS_TAKING_VALUE = new Set(["-R", "--repo", "--hostname"]);
const OTHER_REPOSITORY_OPTION = /^(?:-R|--repo)(?:=|$)|^-R\S/;
const PR_INLINE_BODY = /^(?:-b|--body)(=?)([\s\S]*)$/;
const PR_BODY_FILE = /^(?:-F|--body-file)(=?)([\s\S]*)$/;
const API_FIELD = /^(?:-[fF]|--field|--raw-field)(=?)([\s\S]*)$/;
const PULLS_ENDPOINT = /^\/?repos\/[^/\s]+\/[^/\s]+\/pulls(?:\/\d+)?(\/comments(?:\/\d+(?:\/replies)?)?|\/reviews)?\/?$/;
const ISSUE_COMMENTS_ENDPOINT = /^\/?repos\/[^/\s]+\/[^/\s]+\/issues\/(?:\d+\/comments|comments\/\d+)\/?$/;
const SHELL_SUBSTITUTION = /\$\(|`/;
const UNRESOLVED_PATH = /[$`*?[{]/;

function readerTextOf(body) {
  return SPANS_A_REVIEWER_SKIPS.reduce((text, span) => text.replace(span, " "), String(body).slice(0, MAX_BODY_BYTES));
}

export function readerWordCount(body) {
  return (readerTextOf(body).match(/\S+/g) ?? []).filter((word) => COUNTED_WORD.test(word)).length;
}

export function prWordBudget(directory) {
  const repositoryRoot = findRepositoryRoot(directory);
  if (!repositoryRoot) return DEFAULT_PR_WORD_BUDGET;
  for (const templatePath of PR_TEMPLATE_PATHS) {
    const statedBudget = readBoundedRegularFile(path.join(repositoryRoot, templatePath))?.match(STATED_BUDGET);
    if (statedBudget) return Number(statedBudget[1] ?? statedBudget[2]);
  }
  return DEFAULT_PR_WORD_BUDGET;
}

function escapedForPattern(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function heredocsIn(command) {
  return [...command.matchAll(HEREDOC)].map((heredoc) => {
    const body = heredoc[4] ?? "";
    const bodyEnd = heredoc.index + heredoc[0].length - heredoc[0].slice(heredoc[0].lastIndexOf("\n") + 1).length;
    return { operatorIndex: heredoc.index, linePrefix: command.slice(command.lastIndexOf("\n", heredoc.index) + 1, heredoc.index), body, bodyStart: bodyEnd - body.length };
  });
}

function withHeredocBodiesBlanked(command, heredocs) {
  return heredocs.reduce((blanked, { body, bodyStart }) => blanked.slice(0, bodyStart) + body.replace(/[^\n]/g, " ") + blanked.slice(bodyStart + body.length), command);
}

function readBodyFile(filePath) {
  try {
    const descriptor = fs.openSync(filePath, fs.constants.O_RDONLY | fs.constants.O_NONBLOCK);
    try {
      if (!fs.fstatSync(descriptor).isFile()) return "";
      const buffer = Buffer.alloc(MAX_BODY_BYTES);
      return buffer.toString("utf8", 0, fs.readSync(descriptor, buffer, 0, MAX_BODY_BYTES, 0));
    } finally {
      fs.closeSync(descriptor);
    }
  } catch {
    return "";
  }
}

function positionalWordsOf(ghWords) {
  return ghWords.slice(1).filter((word, index, words) => !word.startsWith("-") && !GH_OPTIONS_TAKING_VALUE.has(words[index - 1]));
}

function flagValue(word, nextWord, flagPattern) {
  const flag = word.match(flagPattern);
  if (!flag) return undefined;
  return flag[1] === "" && flag[2] === "" ? nextWord : flag[2];
}

function prBodySources(ghWords) {
  return ghWords.flatMap((word, index) => {
    const fileValue = flagValue(word, ghWords[index + 1], PR_BODY_FILE);
    if (fileValue !== undefined) return [{ isFile: true, value: fileValue }];
    const inlineValue = flagValue(word, ghWords[index + 1], PR_INLINE_BODY);
    return inlineValue === undefined ? [] : [{ isFile: false, value: inlineValue }];
  });
}

function apiBodySources(ghWords) {
  return ghWords.flatMap((word, index) => {
    const fieldValue = flagValue(word, ghWords[index + 1], API_FIELD);
    if (!fieldValue?.startsWith("body=")) return [];
    const value = fieldValue.slice("body=".length);
    const isFile = FILE_READING_FIELD.test(word) && value.startsWith("@");
    return [{ isFile, value: isFile ? value.slice(1) : value }];
  });
}

function apiFieldsOf(ghWords) {
  return ghWords.flatMap((word, index) => {
    const fieldValue = flagValue(word, ghWords[index + 1], API_FIELD);
    const separator = fieldValue?.indexOf("=") ?? -1;
    return separator > 0 ? [{ name: fieldValue.slice(0, separator), value: fieldValue.slice(separator + 1), isFileFlag: FILE_READING_FIELD.test(word) }] : [];
  });
}

function hostnameOf(ghWords) {
  const index = ghWords.findIndex((word) => word === "--hostname" || word.startsWith("--hostname="));
  if (index === -1) return undefined;
  return ghWords[index] === "--hostname" ? ghWords[index + 1] : ghWords[index].slice("--hostname=".length);
}

function graphqlThreadTarget(mutationText, query, inputVariable, fieldValue) {
  const mutationStart = query.indexOf(mutationText);
  if (mutationText.startsWith("addPullRequestReviewComment")) {
    const inputText = inputVariable === undefined ? query.slice(mutationStart, query.indexOf("}", mutationStart) + 1) : "";
    const repliesInThread = GRAPHQL_IN_REPLY_TO.test(inputText) || fieldValue(`${inputVariable}[inReplyTo]`) !== undefined;
    return repliesInThread ? { unresolved: "replies through addPullRequestReviewComment inReplyTo, whose thread the hook does not look up; reply with addPullRequestReviewThreadReply or the REST replies endpoint" } : null;
  }
  if (mutationText.startsWith("updatePullRequestReviewComment")) return { unresolved: "edits a review comment through GraphQL, whose thread the hook does not look up; edit it with gh api -X PATCH repos/<owner>/<repo>/pulls/comments/<id>" };
  if (!mutationText.startsWith("addPullRequestReviewThreadReply")) return null;
  const threadMatch = query.slice(mutationStart).match(GRAPHQL_THREAD_ID);
  const threadVariable = inputVariable === undefined ? threadMatch?.[2] : `${inputVariable}[pullRequestReviewThreadId]`;
  const threadId = threadMatch?.[1] ?? (threadVariable && fieldValue(threadVariable));
  return threadId ? { threadId } : { unresolved: "sets its pullRequestReviewThreadId through a variable no -f field fills; pass the thread id literally or with -f" };
}

function graphqlReplySources(ghWords) {
  const fields = apiFieldsOf(ghWords);
  const queries = fields.filter(({ name }) => name === "query").map(({ value }) => value);
  const fieldValue = (name) => fields.find((field) => field.name === name)?.value;
  return queries.flatMap((query) =>
    [...query.matchAll(GRAPHQL_REPLY_BODY)].flatMap(([mutationText, literalBody, bodyVariable, inputVariable]) => {
      const target = graphqlThreadTarget(mutationText, query, inputVariable, fieldValue);
      if (literalBody !== undefined) return [{ isFile: false, value: literalBody.replace(/\\n/g, "\n"), isReply: true, target }];
      const bodyFieldName = bodyVariable ?? `${inputVariable}[body]`;
      return fields.filter(({ name }) => name === bodyFieldName).map(({ value, isFileFlag }) => {
        const isFile = isFileFlag && value.startsWith("@");
        return { isFile, value: isFile ? value.slice(1) : value, isReply: true, target };
      });
    }),
  );
}

function restRepliedComment(ghWords, endpoints) {
  const replyEndpoint = endpoints.map((endpoint) => endpoint.match(REVIEW_COMMENT_REPLY_ENDPOINT) ?? endpoint.match(REVIEW_COMMENT_EDIT_ENDPOINT)).find(Boolean);
  if (replyEndpoint) return { repo: replyEndpoint[1], commentId: replyEndpoint[2] };
  const inReplyTo = apiFieldsOf(ghWords).find(({ name }) => name === "in_reply_to")?.value;
  if (inReplyTo === undefined) return null;
  const commentsEndpoint = endpoints.map((endpoint) => endpoint.match(PULL_COMMENTS_ENDPOINT)).find(Boolean);
  return commentsEndpoint ? { repo: commentsEndpoint[1], commentId: inReplyTo } : null;
}

function restThreadTarget(ghWords, endpoints) {
  const replied = restRepliedComment(ghWords, endpoints);
  if (!replied) return null;
  if (replied.repo.includes("{")) return { unresolved: PLACEHOLDER_REPO_REASON };
  if (!/^\d+$/.test(replied.commentId)) return { unresolved: "sets in_reply_to to a value that is not a literal comment id" };
  return replied;
}

function bodySourcesOf(ghWords) {
  const [command, action] = positionalWordsOf(ghWords);
  if (command === "issue" && action === "comment") return prBodySources(ghWords).map((source) => ({ ...source, isReply: true }));
  if (command === "pr" && PR_BODY_ACTIONS.has(action)) return prBodySources(ghWords).map((source) => ({ ...source, isReply: PR_REPLY_ACTIONS.has(action) }));
  if (command !== "api") return [];
  if (ghWords.includes("graphql")) return graphqlReplySources(ghWords);
  const endpoints = ghWords.map((word) => word.split("?")[0].replace(API_HOST_PREFIX, ""));
  const pullsEndpoint = endpoints.map((endpoint) => endpoint.match(PULLS_ENDPOINT)).find(Boolean);
  const isReply = endpoints.some((endpoint) => ISSUE_COMMENTS_ENDPOINT.test(endpoint)) || Boolean(pullsEndpoint?.[1]);
  const target = restThreadTarget(ghWords, endpoints);
  return pullsEndpoint || isReply ? apiBodySources(ghWords).map((source) => ({ ...source, isReply, target })) : [];
}

function stdinText(call) {
  const segmentHeredocs = call.heredocs.filter(({ operatorIndex }) => operatorIndex >= call.start && operatorIndex < call.end);
  if (segmentHeredocs.length > 0) return segmentHeredocs.map(({ body }) => body).join("\n");
  const segmentText = call.blanked.slice(call.start, call.end);
  const hereString = segmentText.match(HERE_STRING);
  if (hereString) return hereString[1] ?? hereString[2] ?? hereString[3];
  const stdinFile = segmentText.match(STDIN_FILE);
  return stdinFile && !UNRESOLVED_PATH.test(stdinFile[2]) ? readBodyFile(path.resolve(call.directory, stdinFile[2])) : "";
}

function variableNamesIn(filePath) {
  return [...filePath.matchAll(/\$\{?([A-Za-z_]\w*)/g)].map(([, name]) => name);
}

function rebindsVariable(name) {
  return new RegExp(String.raw`(?:^|[\s;&|(])(?:(?:export|declare|typeset|local|readonly)\s+(?:-\w+\s+)*)?${name}=|\b(?:read|mapfile|readarray|for)\b[^\n;&|]*?\b${name}\b`);
}

function namedFileText(filePath, call) {
  const writesFile = new RegExp(String.raw`(?:>|\btee(?:\s+-a)?)\s*['"]?${escapedForPattern(filePath)}['"]?(?=[\s;&|)]|$)`);
  const writingHeredoc = call.heredocs.filter(({ operatorIndex }) => operatorIndex < call.start).findLast(({ linePrefix }) => writesFile.test(linePrefix));
  const isRebound = (heredoc) => variableNamesIn(filePath).some((name) => rebindsVariable(name).test(call.blanked.slice(heredoc.operatorIndex, call.start)));
  if (writingHeredoc && !isRebound(writingHeredoc)) return writingHeredoc.body;
  if (UNRESOLVED_PATH.test(filePath)) return { unresolvedPath: filePath };
  return writesFile.test(call.blanked.slice(0, call.start)) ? "" : readBodyFile(path.resolve(call.directory, filePath));
}

function bodyTextOf({ isFile, value }, call) {
  if (!isFile) return SHELL_SUBSTITUTION.test(value) ? stdinText(call) : value;
  if (value !== "-") return namedFileText(value, call);
  const unresolvedStdinPath = call.readPaths.find((readPath) => UNRESOLVED_PATH.test(readPath));
  const text = stdinText(call);
  return text === "" && unresolvedStdinPath !== undefined ? { unresolvedPath: unresolvedStdinPath } : text;
}

function ghCallOf(commandFromGh) {
  for (const { words, readPaths } of simpleCommandsIn(commandFromGh)) {
    const ghIndex = words.findIndex((word) => path.basename(word) === "gh");
    if (ghIndex !== -1) return { ghWords: words.slice(ghIndex), readPaths };
  }
  return { ghWords: [], readPaths: [] };
}

export function pullRequestBodies(command, directory) {
  const heredocs = heredocsIn(command);
  const blanked = withHeredocBodiesBlanked(command, heredocs);
  return [...blanked.matchAll(GH_INVOCATION)].flatMap((invocation) => {
    const start = invocation.index + invocation[0].search(GH_WORD_AT_END);
    const lineEnd = blanked.indexOf("\n", start);
    const { ghWords, readPaths } = ghCallOf(command.slice(start));
    const call = { start, end: lineEnd === -1 ? blanked.length : lineEnd, heredocs, blanked, directory, readPaths };
    const targetsOtherRepository = positionalWordsOf(ghWords)[0] === "api" || ghWords.some((word) => OTHER_REPOSITORY_OPTION.test(word));
    return bodySourcesOf(ghWords).map((source) => ({ text: bodyTextOf(source, call), targetsOtherRepository, isReply: source.isReply, hostname: hostnameOf(ghWords), target: source.target ? { ...source.target, hostname: hostnameOf(ghWords) } : null }));
  });
}

function guardAgentReplyLength(replies) {
  const readerTexts = replies.filter(({ text }) => AGENT_FOOTER.test(text)).map(({ text }) => readerTextOf(text.replace(AGENT_FOOTER_LINE, " ")));
  const opener = readerTexts.map((text) => text.match(AGENT_REPLY_OPENER)?.[1]).find(Boolean);
  if (opener) {
    denyPreToolUse(
      `This agent reply opens with "${opener}". Agreement, thanks or praise from the agent reads as the carbon unit conceding or praising. Open with what changed for the reader instead.`,
    );
  }
  const wordCount = Math.max(0, ...readerTexts.map(readerWordCount));
  if (wordCount <= AGENT_REPLY_WORD_BUDGET) return;
  denyPreToolUse(
    `This agent reply is ${wordCount} reader words, over ${AGENT_REPLY_WORD_BUDGET}. A teammate reads a reply as part of a conversation: open with what the outcome means for them in plain words, then point at the one test or file that shows it. Put the mechanism and file list in a collapsed <details> block, which with code blocks, URLs and the footer does not count.`,
  );
}

export function guardPullRequestBodyLength(command, commandDirectory) {
  const sentBodies = pullRequestBodies(command, commandDirectory);
  const unresolvedPath = sentBodies.find(({ text }) => typeof text !== "string")?.text.unresolvedPath;
  if (unresolvedPath !== undefined) {
    denyPreToolUse(
      `This gh command sends a PR body or reply from ${unresolvedPath}, a path holding a shell variable, glob or command substitution, so the length and opener checks cannot read it. Write the file path literally.`,
    );
  }
  guardAgentReplyLength(sentBodies.filter(({ isReply }) => isReply));
  const bodies = sentBodies.filter(({ isReply }) => !isReply);
  if (bodies.length === 0) return;
  const wordCount = Math.max(...bodies.map(({ text }) => readerWordCount(text)));
  const budget = bodies.some(({ targetsOtherRepository }) => targetsOtherRepository) ? DEFAULT_PR_WORD_BUDGET : prWordBudget(commandDirectory);
  if (wordCount <= budget) return;
  denyPreToolUse(
    `This PR body is ${wordCount} reader words, over the ${budget}-word budget (the repo PR template's stated limit, else ${DEFAULT_PR_WORD_BUDGET}). Reviewers skip long bodies. Cut it to what a reviewer must know: each section a few short bullets of what changes for them and why, no narrated mechanism. Move agent-facing detail into one collapsed <details> block, which with HTML comments, code blocks, images and URLs does not count. A change that still needs more is a stack of smaller PRs.`,
  );
}

const AGENT_PR_POST = /^:robot-blue:[\s\S]*?\bgithub\.com\/[^/\s]+\/[^/\s]+\/pull\/\d/i;
const SPANS_WITHOUT_PROSE = [/\b[a-z][\w+.-]*:\/\/[^\s|>]+/gi, /:[\w+-]+:/g];

export function guardAgentPrPost(messageTexts) {
  const postsWithNumbers = messageTexts.filter((text) => AGENT_PR_POST.test(text) && /\p{Nd}/u.test(SPANS_WITHOUT_PROSE.reduce((prose, span) => prose.replace(span, " "), text)));
  if (postsWithNumbers.length === 0) return;
  denyPreToolUse(
    "This :robot-blue: PR post holds a number outside its links. Teammates decide from the post whether to open the PR, so it says who is affected and what is wrong for them, then asks for a review, in plain words. Benchmarks, line counts and sizes belong in the PR body.",
  );
}

function isDisplayShow(event) {
  return event.kind === "toolUse" && DISPLAY_TOOL.test(event.name) && event.input?.action === "show";
}

function stringsIn(root) {
  const strings = [];
  const waiting = [root];
  while (waiting.length > 0) {
    const value = waiting.pop();
    if (typeof value === "string") strings.push(value);
    if (value !== null && typeof value === "object") waiting.push(...Object.values(value));
  }
  return strings;
}

function collapsedText(text) {
  return String(text).replace(/^[ \t]*>[ \t]?/gm, "").replace(/\s+/g, " ").trim();
}

export async function approvedTexts(transcriptPath) {
  if (typeof transcriptPath !== "string" || !fs.existsSync(transcriptPath)) return [];
  const { sessionEvents } = await import("./session-transcript.mjs");
  let latestPromptText = "";
  let repliesBeforeLatestPrompt = [];
  let repliesSinceLatestPrompt = [];
  for await (const event of sessionEvents(transcriptPath)) {
    if (event.kind === "reply") repliesSinceLatestPrompt.push(event.text);
    if (isDisplayShow(event)) repliesSinceLatestPrompt.push(stringsIn(event.input).join("\n"));
    if (event.kind !== "prompt" || INTERRUPTED_PROMPT.test(String(event.text ?? ""))) continue;
    if (LINE_GLIMMERVOID_TYPED_NOT_THE_OPERATOR.test(String(event.text ?? ""))) {
      latestPromptText = "";
      continue;
    }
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

export function isTextApproved(messageText, [latestPromptText = "", ...shownReplies], requiredContext = "") {
  if (APPROVAL_HOLD_BACK.test(latestPromptText.split(messageText).join(" "))) return false;
  if (holdsWholeSpan(latestPromptText, messageText)) return true;
  const showsContext = (replyText) => requiredContext === "" || collapsedText(replyText).includes(requiredContext);
  return APPROVAL_GO_AHEAD.test(latestPromptText) && shownReplies.some((replyText) => holdsWholeSpan(replyText, messageText) && showsContext(replyText));
}

function ghJson(apiArguments, { hostname }, commandDirectory) {
  const hostArguments = hostname ? ["--hostname", hostname] : [];
  return JSON.parse(execFileSync("gh", ["api", ...hostArguments, ...apiArguments], { cwd: commandDirectory, encoding: "utf8", timeout: THREAD_LOOKUP_TIMEOUT_MS, stdio: ["ignore", "pipe", "pipe"] }));
}

function threadComments(target, commandDirectory) {
  if (target.threadId) {
    const query = "query($id:ID!){viewer{login} node(id:$id){... on PullRequestReviewThread{comments(first:100){nodes{body author{__typename login}}}}}}";
    const { data } = ghJson(["graphql", "-f", `query=${query}`, "-f", `id=${target.threadId}`], target, commandDirectory);
    const nodes = data?.node?.comments?.nodes;
    if (!nodes) throw new Error(`${target.threadId} is not a review thread`);
    return { viewerLogin: data.viewer?.login, comments: nodes.map((node) => ({ login: node.author?.login ?? "ghost", isBot: node.author?.__typename === "Bot", body: String(node.body ?? "") })) };
  }
  const viewerLogin = ghJson(["user"], target, commandDirectory).login;
  const comment = ghJson([`repos/${target.repo}/pulls/comments/${target.commentId}`], target, commandDirectory);
  const rootId = comment.in_reply_to_id ?? comment.id;
  const pullNumber = String(comment.pull_request_url ?? "").match(/\/pulls\/(\d+)$/)?.[1];
  if (!pullNumber) throw new Error(`comment ${target.commentId} names no pull request`);
  const pages = ghJson(["--paginate", "--slurp", `repos/${target.repo}/pulls/${pullNumber}/comments`], target, commandDirectory);
  const thread = pages.flat().filter((entry) => entry.id === rootId || entry.in_reply_to_id === rootId);
  return { viewerLogin, comments: thread.map((entry) => ({ login: entry.user?.login ?? "ghost", isBot: entry.user?.type === "Bot", body: String(entry.body ?? "") })) };
}

function readThread(target, commandDirectory) {
  if (target.unresolved) denyPreToolUse(`This reply goes into a review thread, but the command ${target.unresolved}, so whether it answers feedback a carbon unit wrote, which needs their approval first, is unknown.`);
  try {
    return threadComments(target, commandDirectory);
  } catch (error) {
    denyLookupFailure("review thread", error);
  }
}

function denyLookupFailure(subject, error) {
  const cause = String(error.stderr || error.message).trim().split("\n")[0].slice(0, 200);
  denyPreToolUse(`This post's ${subject} could not be read (${cause}), so whether it answers feedback a carbon unit wrote, which needs their approval first, is unknown. Fix what gh names, or retry if GitHub was unreachable.`);
}

function threadFeedback(target, commandDirectory) {
  const thread = readThread(target, commandDirectory);
  const isAgentPost = (comment) => comment.login === thread.viewerLogin && ENDS_WITH_AGENT_FOOTER.test(comment.body);
  const feedback = thread.comments.filter((comment) => !comment.isBot && !isAgentPost(comment) && !OPENS_WITH_ROBOT_AS_A_TEAMMATE_AGENT.test(comment.body));
  const latest = feedback.at(-1);
  const context = latest ? collapsedText(latest.body).slice(0, CONTEXT_CHARACTERS) : "";
  return { addressees: feedback.map(({ login }) => `@${login}`), context, contextAuthor: latest && `@${latest.login}` };
}

function accountType(login, hostname, commandDirectory) {
  try {
    return ghJson([`users/${login}`], { hostname }, commandDirectory).type;
  } catch (error) {
    if (/HTTP 404/.test(String(error.stderr || error.message))) return "None";
    denyLookupFailure("mentioned accounts", error);
  }
}

function mentionedTeammates(readerText, hostname, commandDirectory) {
  const logins = [...new Set([...readerText.replace(INLINE_CODE, " ").matchAll(MENTION)].map(([, login]) => login))];
  if (logins.length === 0) return [];
  let viewerLogin;
  try {
    viewerLogin = String(ghJson(["user"], { hostname }, commandDirectory).login).toLowerCase();
  } catch (error) {
    denyLookupFailure("viewer account", error);
  }
  return logins.filter((login) => login.toLowerCase() !== viewerLogin && accountType(login, hostname, commandDirectory) === "User").map((login) => `@${login}`);
}

function postedFeedback({ target, text, hostname }, commandDirectory) {
  if (target) return threadFeedback(target, commandDirectory);
  const readerText = readerTextOf(text);
  const marks = [QUOTED_LINE.test(readerText) && "a quoted line", COMMENT_ANCHOR.test(text) && "a link to a comment"].filter(Boolean);
  return { addressees: [...mentionedTeammates(readerText, hostname, commandDirectory), ...marks], context: "" };
}

export async function guardHumanFeedbackReply(toolName, toolInput, commandDirectory, transcriptPath) {
  const command = String(toolInput.command || "");
  if (toolName !== "Bash" || !/\bgh\b/.test(command)) return;
  const replies = pullRequestBodies(command, commandDirectory).filter(({ isReply, text }) => isReply && typeof text === "string");
  let approvals;
  for (const reply of replies) {
    const { addressees, context, contextAuthor } = postedFeedback(reply, commandDirectory);
    if (addressees.length === 0) continue;
    approvals ??= await approvedTexts(transcriptPath);
    if (isTextApproved(reply.text.replace(AGENT_FOOTER_LINE, " ").trim(), approvals, context)) continue;
    denyPreToolUse(
      `This post answers ${[...new Set(addressees)].join(", ")}, so it goes out only once the carbon unit approves its exact text: a reply to a teammate is the human touch point of the review. ` +
        `Show the post without its footer on its own lines, in your reply or a Display pane view${context ? `, under the comment it answers, quoted verbatim with its author and link (the view must hold the first ${CONTEXT_CHARACTERS} characters of ${contextAuthor}'s latest comment in the thread)` : ""}, then post it once their next prompt says to (send, post, reply, go ahead, yes, approved, lgtm) and holds no word that holds it back (no, not, wait, but, instead); text they dictate in their latest prompt passes verbatim. ` +
        "Posts that answer only bots or a teammate's agent (a comment opening with a robot emoji), and the agent's own comments that mention, quote or link no one, go out without approval.",
    );
  }
}
