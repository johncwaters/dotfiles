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

function graphqlReplySources(ghWords) {
  const fields = ghWords.flatMap((word, index) => {
    const fieldValue = flagValue(word, ghWords[index + 1], API_FIELD);
    const separator = fieldValue?.indexOf("=") ?? -1;
    return separator > 0 ? [{ name: fieldValue.slice(0, separator), value: fieldValue.slice(separator + 1), isFileFlag: FILE_READING_FIELD.test(word) }] : [];
  });
  const queries = fields.filter(({ name }) => name === "query").map(({ value }) => value);
  return queries.flatMap((query) =>
    [...query.matchAll(GRAPHQL_REPLY_BODY)].flatMap(([, literalBody, bodyVariable, inputVariable]) => {
      if (literalBody !== undefined) return [{ isFile: false, value: literalBody.replace(/\\n/g, "\n"), isReply: true }];
      const bodyFieldName = bodyVariable ?? `${inputVariable}[body]`;
      return fields.filter(({ name }) => name === bodyFieldName).map(({ value, isFileFlag }) => {
        const isFile = isFileFlag && value.startsWith("@");
        return { isFile, value: isFile ? value.slice(1) : value, isReply: true };
      });
    }),
  );
}

function bodySourcesOf(ghWords) {
  const [command, action] = positionalWordsOf(ghWords);
  if (command === "pr" && PR_BODY_ACTIONS.has(action)) return prBodySources(ghWords).map((source) => ({ ...source, isReply: PR_REPLY_ACTIONS.has(action) }));
  if (command !== "api") return [];
  if (ghWords.includes("graphql")) return graphqlReplySources(ghWords);
  const endpoints = ghWords.map((word) => word.split("?")[0]);
  const pullsEndpoint = endpoints.map((endpoint) => endpoint.match(PULLS_ENDPOINT)).find(Boolean);
  const isReply = endpoints.some((endpoint) => ISSUE_COMMENTS_ENDPOINT.test(endpoint)) || Boolean(pullsEndpoint?.[1]);
  return pullsEndpoint || isReply ? apiBodySources(ghWords).map((source) => ({ ...source, isReply })) : [];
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
    return bodySourcesOf(ghWords).map((source) => ({ text: bodyTextOf(source, call), targetsOtherRepository, isReply: source.isReply }));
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
