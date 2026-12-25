const PLAIN_SED_ARGUMENT_TEXT = /(?:(?<!\S)(?:[12&]?>>?\/dev\/null|2>&1)(?!\S)|'[^'\s]*'|[^;&|\n'"\\<>$`(){}*?[\]~#!])*/y;
const DISCARD_REDIRECT = /^(?:[12&]?>>?\/dev\/null|2>&1)$/;
const SIMPLE_OPTION = /^-(?:[Enrsuz]*i(?:\.[\w.~-]+)?|[Enrsuz]+)$/;
const PLAIN_FILE_WORD = /^[\w./@+,-]+$/;
const SINGLE_QUOTED_SCRIPT = /^'([^']+)'$/;
const ADDRESS = String.raw`(?:\d+|\$|/[^/\\]*/)`;
const SIMPLE_SCRIPT_COMMAND = new RegExp(String.raw`^(?:${ADDRESS}(?:,${ADDRESS})?!?)?(?:s/[^/\\]*/[^/\\]*/[gpiIm\d]*|y/[^/\\]*/[^/\\]*/|[dpPnNDgGhHxq=])$`);
const STATEMENT_END = /^(?:$|[;&|\n])/;
const BARE_SED_PREFIX = /^[\s;&|(]*(?:[^\s;&|(]*\/)?sed$/;
const IN_PLACE_FLAG = /^(?:-[A-Za-z0-9]*i|--in-place)/;
const SUFFIX_TAKING_IN_PLACE_FLAG = /^-[A-Za-z0-9]*i$/;
const EMPTY_SINGLE_QUOTED_WORD = "''";
const SCRIPT_TAKING_FLAG = /^(?:--expression|-f|--file)$/;
const ATTACHED_SCRIPT_FLAG = /^(?:--(?:expression|file)=|-e.)/;
const INLINE_SCRIPT_FLAG = /^-[A-Za-z0-9]*e$/;

function isSimpleScript(word) {
  const script = SINGLE_QUOTED_SCRIPT.exec(word)?.[1];
  return script !== undefined && script.split(";").every((scriptCommand) => SIMPLE_SCRIPT_COMMAND.test(scriptCommand));
}

function plainArgumentWords(scannedCommand, writingCommand, argumentText) {
  const commandPrefix = writingCommand[0].slice(0, writingCommand[0].length - argumentText.length);
  if (!BARE_SED_PREFIX.test(commandPrefix) || scannedCommand.includes("$'")) return null;
  const argumentStart = writingCommand.index + commandPrefix.length;
  PLAIN_SED_ARGUMENT_TEXT.lastIndex = argumentStart;
  const plainText = PLAIN_SED_ARGUMENT_TEXT.exec(scannedCommand)[0];
  if (!STATEMENT_END.test(scannedCommand.slice(argumentStart + plainText.length))) return null;
  return plainText.split(/\s+/).filter((word) => word !== "" && !DISCARD_REDIRECT.test(word));
}

function isPlainFileWord(word) {
  return PLAIN_FILE_WORD.test(word) && !word.startsWith("-");
}

function wordRoleAt(argumentWords, cursor, call) {
  const word = argumentWords[cursor];
  if (call.fileWords.length > 0) return isPlainFileWord(word) ? "file" : "unknown";
  if (word === "-e") return "expressionOption";
  if (SIMPLE_OPTION.test(word)) return "option";
  if (call.scriptWords.length === 0 && !argumentWords.includes("-e") && SINGLE_QUOTED_SCRIPT.test(word)) return "script";
  return isPlainFileWord(word) ? "file" : "unknown";
}

export function simpleInPlaceSedFiles(scannedCommand, writingCommand, argumentText) {
  const argumentWords = plainArgumentWords(scannedCommand, writingCommand, argumentText);
  if (argumentWords === null) return null;
  const call = { scriptWords: [], fileWords: [], isInPlace: false };
  let cursor = 0;
  while (cursor < argumentWords.length) {
    const word = argumentWords[cursor];
    const role = wordRoleAt(argumentWords, cursor, call);
    if (role === "unknown") return null;
    if (role === "expressionOption") call.scriptWords.push(argumentWords[cursor + 1] ?? "");
    if (role === "option" && word.includes("i")) call.isInPlace = true;
    if (role === "script") call.scriptWords.push(word);
    if (role === "file") call.fileWords.push(word);
    cursor += role === "expressionOption" ? 2 : 1;
  }
  const isSimpleCall = call.isInPlace && call.scriptWords.length > 0 && call.fileWords.length > 0 && call.scriptWords.every(isSimpleScript);
  return isSimpleCall ? call.fileWords : null;
}

function inPlaceWordsTakenAt(argumentWords, index, slots) {
  const word = argumentWords[index];
  if (ATTACHED_SCRIPT_FLAG.test(word)) {
    slots.hasInlineScript = true;
    return 1;
  }
  if (SCRIPT_TAKING_FLAG.test(word) || (INLINE_SCRIPT_FLAG.test(word) && !word.includes("i"))) {
    slots.hasInlineScript = true;
    return 2;
  }
  if (SUFFIX_TAKING_IN_PLACE_FLAG.test(word) && argumentWords[index + 1] === EMPTY_SINGLE_QUOTED_WORD) {
    slots.hasEmptyBackupSuffix = true;
    return 2;
  }
  if (!word.startsWith("-")) slots.positionalWords.push(word);
  return 1;
}

export function editedFileWords(commandName, argumentWords, namesExistingPath) {
  if (commandName === "tee") return argumentWords.filter((word) => !word.startsWith("-"));
  if (!argumentWords.some((word) => IN_PLACE_FLAG.test(word))) return [];
  const slots = { positionalWords: [], hasInlineScript: false, hasEmptyBackupSuffix: false };
  let cursor = 0;
  while (cursor < argumentWords.length) cursor += inPlaceWordsTakenAt(argumentWords, cursor, slots);
  const { positionalWords } = slots;
  const isScriptSlotAnExistingPath = slots.hasEmptyBackupSuffix && positionalWords.length > 0 && namesExistingPath(positionalWords[0]);
  const fileWords = slots.hasInlineScript || isScriptSlotAnExistingPath ? positionalWords : positionalWords.slice(1);
  return fileWords.length > 0 ? fileWords : [""];
}
