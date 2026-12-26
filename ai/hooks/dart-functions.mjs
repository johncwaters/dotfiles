import { languageOf, maskNonCode } from "./code-lexer.mjs";

const DART = languageOf("source.dart");
const LONGEST_HEADER = 2000;
const LONGEST_NAME = 200;
const CONTROL_WORDS = new Set(["if", "for", "while", "switch", "catch", "assert", "on", "when"]);
const CONTROL_BLOCK_RE = new RegExp(String.raw`(?:\b(?:else|try|finally|do)|\bon\s{1,80}[\w.<>]+)$`);
const BODY_MARKER_RE = /\b(?:async|sync)\*?$/;
const INITIALIZER_RE = /\)\s{0,80}:\s{0,80}(?:super|this|assert|[_a-z]\w*\s{0,80}=)[^;{}]*$/;
const NAME_BEFORE_RE = /(?:^|[^\w$.])((?:[\w$]+\.)?[\w$]+)(?:<(?:[^()<>]|<(?:[^()<>]|<[^()<>]*>)*>)*>)?$/;
const GETTER_NAME_RE = /\bget\s{1,80}([\w$]+)$/;
const BRANCH_RE = /\b(?:if|for|while|case|catch)\b|&&|\|\||\?\?|\s\?\s/g;

export function maskedDart(source) {
  return maskNonCode(source, DART);
}

export function bracketPartnersIn(code) {
  const openIndexes = [];
  const partnerByIndex = new Map();
  for (const { 0: bracket, index } of code.matchAll(/[()[\]{}]/g)) {
    if ("([{".includes(bracket)) {
      openIndexes.push(index);
      continue;
    }
    const openIndex = openIndexes.pop();
    if (openIndex !== undefined) partnerByIndex.set(openIndex, index).set(index, openIndex);
  }
  return partnerByIndex;
}

export function partsBetween(code, partnerByIndex, { start, end }) {
  const parts = [];
  let partStart = start;
  let index = start;
  while (index < end) {
    const closeIndex = partnerByIndex.get(index);
    if (closeIndex > index) {
      index = closeIndex + 1;
      continue;
    }
    if (code[index] === ",") {
      parts.push({ start: partStart, end: index });
      partStart = index + 1;
    }
    index += 1;
  }
  parts.push({ start: partStart, end });
  return parts.filter((part) => code.slice(part.start, part.end).trim() !== "");
}

function getterHeaderBefore(code, headerEnd) {
  const name = GETTER_NAME_RE.exec(code.slice(Math.max(0, headerEnd - LONGEST_NAME), headerEnd))?.[1];
  return name ? { name, openIndex: headerEnd - 1, closeIndex: headerEnd - 1, isControl: false } : null;
}

function headerBefore(code, partnerByIndex, bodyIndex) {
  const before = code.slice(Math.max(0, bodyIndex - LONGEST_HEADER), bodyIndex);
  const initializer = INITIALIZER_RE.exec(before);
  const headerLength = initializer ? initializer.index + 1 : before.trimEnd().replace(BODY_MARKER_RE, "").trimEnd().length;
  const headerEnd = bodyIndex - before.length + headerLength;
  const openIndex = code[headerEnd - 1] === ")" ? partnerByIndex.get(headerEnd - 1) : undefined;
  if (openIndex === undefined) return getterHeaderBefore(code, headerEnd);
  const name = NAME_BEFORE_RE.exec(code.slice(Math.max(0, openIndex - LONGEST_NAME), openIndex).trimEnd())?.[1] ?? "";
  return { name, openIndex, closeIndex: headerEnd - 1, isControl: CONTROL_WORDS.has(name) };
}

function arrowBodyEnd(code, partnerByIndex, start) {
  let index = start;
  while (index < code.length && !";,)]}".includes(code[index])) index = (partnerByIndex.get(index) ?? index) + 1;
  return index;
}

export function parametersBetween(code, partnerByIndex, { openIndex, closeIndex }) {
  return partsBetween(code, partnerByIndex, { start: openIndex + 1, end: closeIndex }).flatMap((part) => {
    const text = code.slice(part.start, part.end);
    const groupIndex = part.start + text.search(/\S/);
    if (!"{[".includes(code[groupIndex])) return [part];
    return partsBetween(code, partnerByIndex, { start: groupIndex + 1, end: partnerByIndex.get(groupIndex) });
  });
}

export function overriddenParameterRanges(code, partnerByIndex) {
  return Array.from(code.matchAll(/@override\b[^;{}(]{0,400}\(/g), ({ 0: header, index }) => ({ start: index + header.length - 1, end: partnerByIndex.get(index + header.length - 1) ?? code.length }));
}

export function dartFunctionsIn(code, partnerByIndex) {
  const functions = [];
  const overriddenIndexes = new Set(overriddenParameterRanges(code, partnerByIndex).map(({ start }) => start));
  for (const { 0: opener, index } of code.matchAll(/\{|=>/g)) {
    const header = headerBefore(code, partnerByIndex, index);
    if (!header || header.isControl) continue;
    const bodyStart = index + opener.length;
    const bodyEnd = opener === "{" ? partnerByIndex.get(index) : arrowBodyEnd(code, partnerByIndex, bodyStart);
    if (bodyEnd === undefined) continue;
    const hasDictatedParameters = /^_?[A-Z]/.test(header.name) || header.name === "copyWith" || overriddenIndexes.has(header.openIndex);
    functions.push({ ...header, hasDictatedParameters, isBlock: opener === "{", bodyStart, bodyEnd, parameters: parametersBetween(code, partnerByIndex, header) });
  }
  return functions;
}

function ownBodyOf(code, functions, { bodyStart, bodyEnd }) {
  let body = "";
  for (const nested of functions) {
    if (nested.bodyStart <= bodyStart || nested.bodyEnd > bodyEnd || nested.bodyStart < bodyStart + body.length) continue;
    body += code.slice(bodyStart + body.length, nested.bodyStart) + code.slice(nested.bodyStart, nested.bodyEnd).replace(/[^\n]/g, " ");
  }
  return body + code.slice(bodyStart + body.length, bodyEnd);
}

function isControlBlock(code, partnerByIndex, openIndex) {
  const before = code.slice(Math.max(0, openIndex - LONGEST_NAME), openIndex).trimEnd();
  return CONTROL_BLOCK_RE.test(before) || headerBefore(code, partnerByIndex, openIndex)?.isControl === true;
}

function deepestControlBlock(code, partnerByIndex, ownBody, bodyStart) {
  const openBlocks = [];
  let deepest = 0;
  for (const { 0: brace, index } of ownBody.matchAll(/[{}]/g)) {
    if (brace === "}") openBlocks.pop();
    if (brace === "{") openBlocks.push(isControlBlock(code, partnerByIndex, bodyStart + index) ? 1 : 0);
    deepest = Math.max(deepest, openBlocks.reduce((total, weight) => total + weight, 0));
  }
  return deepest;
}

export function measuredFunctionsIn(code, partnerByIndex) {
  const functions = dartFunctionsIn(code, partnerByIndex);
  return functions.map((dartFunction) => {
    const ownBody = ownBodyOf(code, functions, dartFunction);
    return {
      ...dartFunction,
      lineCount: code.slice(dartFunction.openIndex, dartFunction.bodyEnd).split("\n").filter((line) => line.trim() !== "").length,
      complexity: 1 + (ownBody.match(BRANCH_RE) ?? []).length,
      blockDepth: deepestControlBlock(code, partnerByIndex, ownBody, dartFunction.bodyStart),
    };
  });
}
