import path from "node:path";

const LONGEST_SHOWN_SIDE = 200;
const END_OF_TEXT = "(?![^])";
const ESCAPED = String.raw`\\[^]`;
const SLASH_COMMENT = String.raw`(?<comment>(?<!\b(?:https?|wss?|ftp|file):)\/\/[^\n]*|\/\*[^]*?(?:\*\/|${END_OF_TEXT}))`;
const TRIPLE_QUOTED = String.raw`"""(?:\\[^]?|[^\\])*?(?:"""|${END_OF_TEXT})|'''(?:\\[^]?|[^\\])*?(?:'''|${END_OF_TEXT})`;
const PLAIN_QUOTED = String.raw`"(?:\\[^]|[^"\\\n])*"|'(?:\\[^]|[^'\\\n])*'`;
const MULTILINE_QUOTED = String.raw`"(?:\\[^]?|[^\\])*?(?:"|${END_OF_TEXT})`;
const BACKTICKED = "`[^`]*`";
const WORD_BEFORE_VALUE = String.raw`\b(?:as|await|case|default|delete|do|else|export|extends|from|import|in|instanceof|is|keyof|new|of|return|throw|typeof|void|yield)`;
const QUOTE_IN_JSX_TEXT = [
  String.raw`(?<=\w)(?<!${WORD_BEFORE_VALUE})["']`,
  String.raw`(?<=\w[ \t]{1,80})(?<!${WORD_BEFORE_VALUE}[ \t]{1,80})\u0060(?:[^\u0060<{\n]*\u0060)?`,
  String.raw`(?<=[^=]>)\u0060(?=<\/)`,
].join("|");
const REGEX_LITERAL = String.raw`(?<=(?:[(,=:[!&|?{;]|=>|\b(?:return|typeof|case)|^)\s{0,80})\/(?![*\/])(?:\\.|\[(?:\\.|[^\]\\\n])*\]?|[^\/\\[\n])+\/?[a-z]*`;
const HASH_AFTER_SPACE = String.raw`(?<comment>(?<![^\s;()&|])#[^\n]*)`;
const SHELL_HEREDOC = String.raw`(?<!<)<<[-~]?[ \t]*(?:'(?<quotedWord>[\w-]+)'|"(?<doubleQuotedWord>[\w-]+)"|\\?(?<plainWord>[A-Za-z_]\w*))`;
const ATTACHED_HEREDOC = String.raw`(?<!<)<<[-~]?(?:'(?<quotedWord>[\w-]+)'|"(?<doubleQuotedWord>[\w-]+)"|(?<plainWord>[A-Z_][A-Z0-9_]*)\b)`;
const SHELL_ARITHMETIC = String.raw`\(\((?:[^()\n]|\([^()\n]*\))*\)\)`;
const SHELL_CASE_OPEN = String.raw`(?<caseOpen>(?<=(?:^|[\n;&|(]|\b(?:then|do|else|in))[ \t]{0,80})case(?=[ \t]))`;
const SHELL_CASE_CLOSE = String.raw`(?<caseClose>(?<![\w$-])esac(?![\w-]))`;

function languageOfTokens(tokens, nesting = {}) {
  return {
    codeToken: new RegExp(tokens.join("|"), "g"),
    quotedToken: nesting.quotedTokens ? new RegExp(nesting.quotedTokens.join("|"), "g") : null,
    quote: nesting.quote ?? null,
  };
}

const SCRIPT = languageOfTokens(
  [SLASH_COMMENT, QUOTE_IN_JSX_TEXT, PLAIN_QUOTED, REGEX_LITERAL, ESCAPED, "(?<open>[`{])", String.raw`(?<close>\})`],
  { quote: "`", quotedTokens: [ESCAPED, String.raw`(?<open>\$\{)`, "(?<close>`)"] },
);
const SHELL = languageOfTokens(
  [HASH_AFTER_SPACE, ESCAPED, String.raw`\$'(?:\\[^]|[^'\\])*'`, "'[^']*'", SHELL_ARITHMETIC, SHELL_CASE_OPEN, SHELL_CASE_CLOSE, SHELL_HEREDOC, String.raw`(?<newline>\n)`, String.raw`(?<open>["(])`, String.raw`(?<close>\))`],
  { quote: "\"", quotedTokens: [ESCAPED, String.raw`(?<open>\$\()`, "(?<close>\")"] },
);
const RUST = languageOfTokens([SLASH_COMMENT, String.raw`\bb?r(?<hashes>#*)"[^]*?(?:"\k<hashes>|${END_OF_TEXT})`, MULTILINE_QUOTED, String.raw`'(?:\\[^'\n]+|[^'\\\n])'`]);
const SLASH = languageOfTokens([SLASH_COMMENT, TRIPLE_QUOTED, PLAIN_QUOTED, BACKTICKED, ESCAPED]);
const STYLE = languageOfTokens([String.raw`(?<comment>\/\*[^]*?(?:\*\/|${END_OF_TEXT}))`, PLAIN_QUOTED, ESCAPED]);
const PYTHON = languageOfTokens([String.raw`(?<comment>#[^\n]*)`, TRIPLE_QUOTED, PLAIN_QUOTED, ESCAPED]);
const HASH = languageOfTokens([HASH_AFTER_SPACE, ESCAPED, TRIPLE_QUOTED, PLAIN_QUOTED, ATTACHED_HEREDOC, String.raw`(?<newline>\n)`]);
const DASH = languageOfTokens([String.raw`(?<comment>--[^\n]*)`, PLAIN_QUOTED, ESCAPED]);

const EXTENSIONS_BY_LANGUAGE = [
  [SCRIPT, [".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts"]],
  [SHELL, [".sh", ".bash", ".zsh"]],
  [RUST, [".rs"]],
  [PYTHON, [".py", ".gd"]],
  [SLASH, [".java", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".go", ".swift", ".kt", ".kts", ".scala", ".dart", ".php", ".proto", ".groovy", ".sol"]],
  [STYLE, [".css", ".scss", ".less"]],
  [HASH, [".rb", ".fish", ".pl", ".pm", ".r", ".jl", ".tcl", ".nix", ".tf", ".cmake", ".ex", ".exs"]],
  [DASH, [".sql", ".lua", ".hs", ".elm"]],
];
const LANGUAGE_BY_EXTENSION = new Map(EXTENSIONS_BY_LANGUAGE.flatMap(([language, extensions]) => extensions.map((extension) => [extension, language])));

export function languageOf(filePath) {
  return LANGUAGE_BY_EXTENSION.get(path.extname(String(filePath)).toLowerCase()) ?? null;
}

export function isScriptPath(filePath) {
  return languageOf(filePath) === SCRIPT;
}

function lineEndsByWord(text) {
  const endsByWord = new Map();
  for (const { 0: line, 1: word, index } of text.matchAll(/^[ \t]*([\w-]+)[ \t]*$/gm)) {
    if (!endsByWord.has(word)) endsByWord.set(word, []);
    endsByWord.get(word).push(index + line.length);
  }
  return endsByWord;
}

function indexAfterHeredocs(state, text, bodyStart) {
  state.lineEndsByWord ??= lineEndsByWord(text);
  return state.awaitedEndWords.reduce(
    (bodyIndex, endWord) => state.lineEndsByWord.get(endWord)?.find((lineEnd) => lineEnd > bodyIndex) ?? bodyIndex,
    bodyStart,
  );
}

function spanInsideQuote(state, token, end) {
  const { open, close } = token.groups;
  if (open) state.openScopes.push("bracket");
  if (close) state.openScopes.pop();
  return open || close ? { start: state.quoteStart, end } : null;
}

function heredocSpan(text, state, token, end) {
  if (state.awaitedEndWords.length === 0) return null;
  const bodyEnd = indexAfterHeredocs(state, text, end);
  state.awaitedEndWords = [];
  return { start: token.index, end: bodyEnd };
}

function changeScope(state, token, quote) {
  if (token.groups.open) state.openScopes.push(token.groups.open === quote ? quote : "bracket");
  if (token.groups.caseOpen) state.openScopes.push("case");
  if (token.groups.caseClose && state.openScopes.at(-1) === "case") state.openScopes.pop();
  if (token.groups.close && state.openScopes.at(-1) !== "case") state.openScopes.pop();
  if (state.openScopes.at(-1) === quote) state.quoteStart = token.index;
  return null;
}

function spanInCode(text, state, token, { end, quote }) {
  const { comment, open, close, caseOpen, caseClose, newline, quotedWord, doubleQuotedWord, plainWord } = token.groups ?? {};
  if (open ?? close ?? caseOpen ?? caseClose) return changeScope(state, token, quote);
  if (newline) return heredocSpan(text, state, token, end);
  const endWord = quotedWord ?? doubleQuotedWord ?? plainWord;
  if (!endWord) return { start: token.index, end, isComment: comment !== undefined };
  state.awaitedEndWords.push(endWord);
  return null;
}

export function* nonCodeSpansOf(text, { codeToken, quotedToken, quote }) {
  const state = { openScopes: [], awaitedEndWords: [], lineEndsByWord: null, quoteStart: 0 };
  let index = /^(?:#!(?!\[)[^\n]*)?/.exec(text)[0].length;
  while (index < text.length) {
    const isQuoted = quote !== null && state.openScopes.at(-1) === quote;
    const pattern = isQuoted ? quotedToken : codeToken;
    pattern.lastIndex = index;
    const token = pattern.exec(text);
    if (!token) return;
    const end = pattern.lastIndex;
    const span = isQuoted ? spanInsideQuote(state, token, end) : spanInCode(text, state, token, { end, quote });
    if (span) yield span;
    index = span?.end ?? end;
  }
}

export function maskNonCode(text, language, { quoteFill = "_", isKeepingComments = false } = {}) {
  const codeParts = [];
  let codeStart = 0;
  for (const { start, end, isComment } of nonCodeSpansOf(text, language)) {
    if (isComment && isKeepingComments) continue;
    codeParts.push(text.slice(codeStart, start), text.slice(start, end).replace(/[^\n]/g, isComment ? " " : quoteFill));
    codeStart = end;
  }
  return [...codeParts, text.slice(codeStart)].join("");
}

export function codeLinesOf(text, language) {
  const shownLines = text.split("\n");
  return maskNonCode(text, language, { quoteFill: " " }).split("\n")
    .map((code, index) => ({ line: shownLines[index], code }))
    .filter(({ code }) => code.trim() !== "");
}

export function enclosingBracketIndexBefore(code, index, longestLookBack) {
  let depth = 0;
  for (let position = index - 1; position >= Math.max(0, index - longestLookBack); position--) {
    if (")]}".includes(code[position])) depth++;
    if (!"([{".includes(code[position])) continue;
    if (depth === 0) return position;
    depth--;
  }
  return -1;
}

export function shownLineAt(text, index) {
  const [before] = text.slice(Math.max(0, index - LONGEST_SHOWN_SIDE), index).split("\n").slice(-1);
  const [after] = text.slice(index, index + LONGEST_SHOWN_SIDE).split("\n");
  return `${before}${after}`.trim();
}
