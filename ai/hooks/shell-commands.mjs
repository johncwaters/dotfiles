import os from "node:os";

const SHELL_WORD_ON_LINE = /(?:^|[;&|(\s])(?:\S*\/)?(?:(?:ba|z|da|k)?sh|eval)(?=$|[\s;&|)])/;
const HEREDOC = /<<-?[ \t]*(['"]?)([A-Za-z_]\w*)\1([^\n]*\n)([\s\S]*?\n)?([ \t]*\2[ \t]*(?=\n|$))/g;
const UNQUOTED_TOKEN = /\\(?<escaped>.)|'(?<singleQuoted>[^']*)'|(?<doubleQuote>")|(?<opener>[$<>]\(|`)|\$(?:(?<bareName>HOME|USER)\b|\{(?<bracedName>HOME|USER)\})|(?<redirection>&>>?|<<<|<<-?|<>|[<>]&|>>|>\||[<>])|(?<separator>[;&|\n()])|(?<space>[ \t\r]+)|(?<text>[^\\'"$`<>;&|\n() \t\r]+|[^])/y;
const DOUBLE_QUOTED_TOKEN = /\\(?<escaped>[$`"\\])|(?<doubleQuote>")|(?<opener>\$\(|`)|\$(?:(?<bareName>HOME|USER)\b|\{(?<bracedName>HOME|USER)\})|(?<text>[^\\"$`]+|[^])/y;
const READ_REDIRECTIONS = new Set(["<", "<>"]);
export const SHELL_RUNS_NEXT_WORD = /(?:\b(?:ba|z|da|k)?sh\s+(?:-\S+\s+)*-[A-Za-z]*c|\beval)\s*$/;

export function maskLiteralHeredocBodies(command) {
  return command.replace(HEREDOC, (heredoc, quote, delimiter, header, body = "", terminator, offset) => {
    const textBeforeHeredoc = command.slice(command.lastIndexOf("\n", offset) + 1, offset);
    const isShellInput = SHELL_WORD_ON_LINE.test(`${textBeforeHeredoc} ${header}`);
    const canExpandCommands = quote === "" && /\$\(|`/.test(body);
    if (isShellInput || canExpandCommands) return heredoc;
    return `<<${quote}${delimiter}${quote}${header}${terminator}`;
  });
}

function openFrame(closer, openedAt) {
  return { closer, openedAt, isInDoubleQuotes: false, word: null, redirection: "", words: [], readPaths: [] };
}

function endWord(frame) {
  const { word, redirection } = frame;
  if (word === null) return;
  frame.word = null;
  frame.redirection = "";
  if (redirection === "") frame.words.push(word);
  if (READ_REDIRECTIONS.has(redirection)) frame.readPaths.push(word);
}

function endCommand(frame, commands) {
  endWord(frame);
  if (frame.words.length > 0 || frame.readPaths.length > 0) commands.push({ words: frame.words, readPaths: frame.readPaths });
  frame.words = [];
  frame.readPaths = [];
  frame.redirection = "";
}

function startRedirection(frame, redirection) {
  if (/^\d+$/.test(frame.word ?? "")) frame.word = null;
  endWord(frame);
  frame.redirection = redirection;
}

function literalTextOf(token, frame) {
  const variableName = token.bareName ?? token.bracedName;
  if (variableName === "HOME") return os.homedir();
  if (variableName === "USER") return os.userInfo().username;
  const isHomeShorthand = frame.word === null && !frame.isInDoubleQuotes && /^~(?:\/|$)/.test(token.text ?? "");
  if (isHomeShorthand) return `${os.homedir()}${token.text.slice(1)}`;
  return token.escaped ?? token.singleQuoted ?? token.text ?? "";
}

function applyToken(token, frame, commands) {
  if (token.separator) return endCommand(frame, commands);
  if (token.space) return endWord(frame);
  if (token.redirection) return startRedirection(frame, token.redirection);
  if (token.doubleQuote) frame.isInDoubleQuotes = !frame.isInDoubleQuotes;
  frame.word = (frame.word ?? "") + literalTextOf(token, frame);
}

function isClosing(token, frame) {
  return frame.closer !== "" && (token.separator ?? token.opener) === frame.closer;
}

export function simpleCommandsIn(command) {
  const source = maskLiteralHeredocBodies(command.replace(/\\\r?\n/g, " "));
  const commands = [];
  const frames = [openFrame("", 0)];
  let index = 0;
  while (index < source.length) {
    const frame = frames.at(-1);
    if (source[index] === "#" && frame.word === null && !frame.isInDoubleQuotes) {
      const lineEnd = source.indexOf("\n", index);
      index = lineEnd === -1 ? source.length : lineEnd;
      continue;
    }
    const tokenPattern = frame.isInDoubleQuotes ? DOUBLE_QUOTED_TOKEN : UNQUOTED_TOKEN;
    tokenPattern.lastIndex = index;
    const { 0: tokenText, groups: token } = tokenPattern.exec(source);
    const tokenStart = index;
    index += tokenText.length;
    if (isClosing(token, frame)) {
      endCommand(frame, commands);
      frames.pop();
      const outerFrame = frames.at(-1);
      outerFrame.word = (outerFrame.word ?? "") + source.slice(frame.openedAt, index);
      continue;
    }
    const opensGroup = token.opener ?? (token.separator === "(" ? "(" : undefined);
    if (token.separator === "(") endCommand(frame, commands);
    if (opensGroup) {
      frames.push(openFrame(opensGroup === "`" ? "`" : ")", tokenStart));
      continue;
    }
    applyToken(token, frame, commands);
  }
  for (const frame of frames) endCommand(frame, commands);
  return commands;
}

export function closingQuoteIndex(command, openingIndex) {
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

export function withoutShellComments(command) {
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

export function maskQuotedTextForWriteScan(rawCommand) {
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
