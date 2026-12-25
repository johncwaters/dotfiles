import { languageOf, nonCodeSpansOf } from "./code-lexer.mjs";

const VALUE_POSITION_RE = /(?:[=(,[:|+*&-]|=>|\breturn|\bbreak)$/;
const STRUCT_PATH_RE = /(?:^|[;{}(,=&]|\breturn)\s*(?:\w+::)*[A-Z]\w*(?:::<[^<>]*>)?$/;
const ELSE_KEYWORD_RE = new RegExp("\\belse\\b", "g");
const ENDS_WITH_ELSE_RE = new RegExp("\\belse$");
const LONGEST_LOOK_BACK = 200;

function maskStringsAndComments(content) {
  const codeParts = [];
  let codeStart = 0;
  for (const { start, end, isComment } of nonCodeSpansOf(content, languageOf("source.rs", "//"))) {
    codeParts.push(content.slice(codeStart, start), content.slice(start, end).replace(/[^\n]/g, isComment ? " " : "_"));
    codeStart = end;
  }
  return [...codeParts, content.slice(codeStart)].join("");
}

function outlineOf(code) {
  const openIndexes = [];
  const partnerByIndex = new Map();
  const ifIndexByOpen = new Map();
  let lastIfIndex = -1;
  for (const { 0: token, index } of code.matchAll(/\bif\b|[{}]/g)) {
    if (token === "if") lastIfIndex = index;
    if (token === "{") {
      openIndexes.push(index);
      ifIndexByOpen.set(index, lastIfIndex);
    }
    if (token !== "}" || openIndexes.length === 0) continue;
    const openIndex = openIndexes.pop();
    partnerByIndex.set(index, openIndex).set(openIndex, index);
  }
  return { partnerByIndex, ifIndexByOpen };
}

function lastCodeIndexBefore(code, index) {
  let candidate = index - 1;
  while (candidate >= 0 && /\s/.test(code[candidate])) candidate -= 1;
  return candidate;
}

function codeEndingAt(code, endIndex, startIndex = 0) {
  return code.slice(Math.max(startIndex, endIndex + 1 - LONGEST_LOOK_BACK), endIndex + 1);
}

function shownLineAt(source, index) {
  const [before] = source.slice(Math.max(0, index - LONGEST_LOOK_BACK), index).split("\n").slice(-1);
  const [after] = source.slice(index, index + LONGEST_LOOK_BACK).split("\n");
  return `${before}${after}`.trim();
}

function blockEnding(code, partnerByIndex, open, close) {
  const lastIndex = lastCodeIndexBefore(code, close);
  if (lastIndex <= open) return "statement";
  if (code[lastIndex] === ";") return /(?:^|[;{}])\s*(?:return|break|continue)\b[^;]*;$/.test(codeEndingAt(code, lastIndex, open)) ? "exit" : "statement";
  if (code[lastIndex] !== "}") return "value";
  const structOpen = partnerByIndex.get(lastIndex);
  const isStruct = STRUCT_PATH_RE.test(codeEndingAt(code, lastCodeIndexBefore(code, structOpen), open + 1).trimStart());
  return isStruct ? "value" : "statement";
}

function isPlainValue(code, { partnerByIndex, ifIndexByOpen }, elseIndex) {
  const thenClose = lastCodeIndexBefore(code, elseIndex);
  const thenOpen = partnerByIndex.get(thenClose);
  const afterElse = elseIndex + "else".length;
  const elseOpen = afterElse + /^\s*/.exec(code.slice(afterElse))[0].length;
  const elseClose = partnerByIndex.get(elseOpen);
  if (thenOpen === undefined || elseClose === undefined) return false;
  const beforeIf = codeEndingAt(code, lastCodeIndexBefore(code, ifIndexByOpen.get(thenOpen)));
  if (ENDS_WITH_ELSE_RE.test(beforeIf)) return false;
  const endings = [blockEnding(code, partnerByIndex, thenOpen, thenClose), blockEnding(code, partnerByIndex, elseOpen, elseClose)];
  if (VALUE_POSITION_RE.test(beforeIf)) return !endings.includes("statement") && endings.includes("value");
  const isTail = /^\s*(?:\}|$)/.test(code.slice(elseClose + 1));
  return isTail && endings.every((ending) => ending === "value");
}

export function scanRustElseLines(content) {
  const source = String(content);
  const code = maskStringsAndComments(source);
  const outline = outlineOf(code);
  return [...code.matchAll(ELSE_KEYWORD_RE)]
    .filter(({ index }) => code[lastCodeIndexBefore(code, index)] === "}" && !isPlainValue(code, outline, index))
    .map(({ index }) => shownLineAt(source, index));
}
