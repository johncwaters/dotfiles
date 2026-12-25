import { callsInCycles } from "./call-cycles.mjs";
import { languageOf, nonCodeSpansOf } from "./code-lexer.mjs";
import { bracketPartnersIn, dartFunctionsIn, maskedDart } from "./dart-functions.mjs";
import { framesAround, nestedInFrames } from "./nested-frames.mjs";

const DART = languageOf("source.dart");
const LONGEST_NAME = 200;
const FILE_ID = "file";
const ITERATING_CALL = String.raw`\.(?:any|every|expand|firstWhere|fold|forEach|lastWhere|map|reduce|removeWhere|retainWhere|singleWhere|skipWhile|sort|takeWhile|where)(?:<[^()]{0,200}>)?`;
const TYPE_BODY_RE = /\b(?:class|mixin|extension|enum)\s[^{};]{0,2000}\{/g;
const TYPE_NAME_RE = /\b(?:class|mixin|extension|enum|type)\s+(?!class\b|type\b)([\w$]+)/;
const CALL_RE = /(?<=^|[^\w$.]|\.{3})(?:(this|_*[A-Z][\w$]*)\.)?([a-z_$][\w$]*)(?:<[^()<>;]{0,200}>)?\(/g;
const PASSED_NAME_RE = new RegExp(String.raw`${ITERATING_CALL}\(\s*(?:(this)\.)?([a-z_$][\w$]*)\s*[,)]`, "g");
const LOCAL_NAME_RE = /[\w$>?\]]\s+([a-z_$][\w$]*)\s*(?:=(?!=)|;|\bin\b)/g;
const PATTERN_NAME_RE = /\b(?:final|var)\s+(?:[\w$.]+(?:<[^()<>;]{0,200}>)?\??\s+)?([a-z_$][\w$]*)\s*[,)\]}]/g;
const DESTRUCTURED_RE = /\b(?:final|var)\s+[\w$.]*\s*[([{]([^;=]{0,300})[)\]}]\s*=(?!=)/g;
const PARAMETER_NAME_RE = /([\w$]+)\s*(?:\([^()]*\)\s*\??\s*)?$/;
const CALLABLE_NAME_RE = /^_*[a-z$][\w$]*$/;
const SPAWN_BEFORE_RE = /\bunawaited\(\s{0,80}$/;
const STATEMENT_BEFORE_RE = /[;{})]\s{0,80}$/;
const ITERATING_CALL_END_RE = new RegExp(`${ITERATING_CALL}$`);
const SWITCH_HEAD_RE = /\bswitch\s{0,80}$/;
const CASE_START_RE = /\s*(?:case|default)\b/y;

function withInterpolatedCode(source) {
  const maskedParts = [];
  let copiedUpTo = 0;
  const code = maskedDart(source);
  for (const { start, end, isComment } of nonCodeSpansOf(source, DART)) {
    if (isComment || /(?:^|[^\w$])r$/.test(source.slice(Math.max(0, start - 2), start))) continue;
    for (const { 0: interpolation, 1: innerCode, index } of source.slice(start, end).matchAll(/(?<!\\)\$\{([^{}'"]{0,500})\}/g)) {
      maskedParts.push(code.slice(copiedUpTo, start + index), " (", innerCode, ")");
      copiedUpTo = start + index + interpolation.length;
    }
  }
  return [...maskedParts, code.slice(copiedUpTo)].join("");
}

function enclosingOpenersIn(code) {
  const openIndexes = [];
  const enclosingByOpener = new Map();
  for (const { 0: bracket, index } of code.matchAll(/[()[\]{}]/g)) {
    if (!"([{".includes(bracket)) {
      openIndexes.pop();
      continue;
    }
    enclosingByOpener.set(index, openIndexes.at(-1));
    openIndexes.push(index);
  }
  return enclosingByOpener;
}

function isIteratingCallback(code, enclosingByOpener, { openIndex }) {
  const callIndex = enclosingByOpener.get(openIndex);
  return code[callIndex] === "(" && ITERATING_CALL_END_RE.test(code.slice(Math.max(0, callIndex - LONGEST_NAME), callIndex).trimEnd());
}

function isSwitchArm(code, { partnerByIndex, enclosingByOpener }, { isBlock, openIndex }) {
  const switchIndex = enclosingByOpener.get(openIndex);
  if (isBlock || code[switchIndex] !== "{") return false;
  CASE_START_RE.lastIndex = switchIndex + 1;
  const subjectEnd = switchIndex - 1 - /\s*$/.exec(code.slice(Math.max(0, switchIndex - LONGEST_NAME), switchIndex))[0].length;
  const subjectStart = code[subjectEnd] === ")" ? partnerByIndex.get(subjectEnd) : undefined;
  return subjectStart !== undefined && !CASE_START_RE.test(code) && SWITCH_HEAD_RE.test(code.slice(Math.max(0, subjectStart - LONGEST_NAME), subjectStart));
}

function localNamesOf(code, { bodyStart, bodyEnd, parameters }) {
  const parameterNames = parameters.map(({ start, end }) => PARAMETER_NAME_RE.exec(code.slice(start, end).split("=")[0].trimEnd())?.[1]);
  const body = code.slice(bodyStart, bodyEnd);
  const boundNames = [LOCAL_NAME_RE, PATTERN_NAME_RE].flatMap((pattern) => Array.from(body.matchAll(pattern), ([, name]) => name));
  const destructuredNames = Array.from(body.matchAll(DESTRUCTURED_RE), ([, names]) => names.match(/[a-z_$][\w$]*/g) ?? []).flat();
  return new Set([...parameterNames, ...boundNames, ...destructuredNames]);
}

function scopesIn(code, partnerByIndex) {
  const typeScopes = Array.from(code.matchAll(TYPE_BODY_RE), ({ 0: header, index }) => {
    const openIndex = index + header.length - 1;
    return { id: `type ${openIndex}`, typeName: TYPE_NAME_RE.exec(header)?.[1], start: openIndex, end: partnerByIndex.get(openIndex) ?? code.length, isType: true };
  });
  const enclosingByOpener = enclosingOpenersIn(code);
  const functions = dartFunctionsIn(code, partnerByIndex).filter((dartFunction) => !isSwitchArm(code, { partnerByIndex, enclosingByOpener }, dartFunction));
  const functionScopes = functions.map((dartFunction) => ({
    ...dartFunction, id: dartFunction.bodyStart, start: dartFunction.bodyStart, end: dartFunction.bodyEnd,
    isStatic: /\bstatic\b[^;{}]*$/.test(code.slice(Math.max(0, dartFunction.openIndex - LONGEST_NAME), dartFunction.openIndex)),
    firstAwaitIndex: firstAwaitIndexIn(code, dartFunction),
    isPassedThrough: dartFunction.name === "" && isIteratingCallback(code, enclosingByOpener, dartFunction),
  }));
  return [...typeScopes, ...functionScopes];
}

function callsIn(code, scopes, partnerByIndex) {
  const headerIndexes = new Set(scopes.map(({ openIndex }) => openIndex));
  const calls = Array.from(code.matchAll(CALL_RE), ({ 0: call, 1: receiver, 2: name, index }) => ({ name, receiver, start: index, end: index + call.length, openIndex: index + call.length - 1 }))
    .filter(({ openIndex }) => !headerIndexes.has(openIndex))
    .map((call) => ({ ...call, isStatement: STATEMENT_BEFORE_RE.test(code.slice(Math.max(0, call.start - LONGEST_NAME), call.start)) && /^\s{0,80};/.test(code.slice(partnerByIndex.get(call.openIndex) + 1, partnerByIndex.get(call.openIndex) + LONGEST_NAME)) }));
  const passedNames = Array.from(code.matchAll(PASSED_NAME_RE), ({ 0: call, 1: receiver, 2: name, index }) => ({ name, receiver, start: index, end: index + call.length }));
  return [...calls, ...passedNames].filter(({ start }) => !SPAWN_BEFORE_RE.test(code.slice(Math.max(0, start - LONGEST_NAME), start))).map((call) => ({ ...call, isCall: true }));
}

function memberTargetOf({ name, receiver }, scopes, { idByKey, staticIds }) {
  const typeScope = scopes.find(({ isType, typeName }) => isType && (receiver === "this" || receiver === typeName));
  const memberId = idByKey.get(`${typeScope?.id} ${name}`);
  return receiver === "this" || staticIds.has(memberId) ? memberId : undefined;
}

function targetOf(call, scopes, declarations) {
  if (call.receiver) return memberTargetOf(call, scopes, declarations);
  const { name } = call;
  const { localNamesById, idByKey } = declarations;
  for (const scope of scopes) {
    const targetId = idByKey.get(`${scope.id} ${name}`);
    if (targetId !== undefined) return targetId;
    if (!scope.isType && localNamesById.get(scope.id).has(name)) return undefined;
  }
  return idByKey.get(`${FILE_ID} ${name}`);
}

function firstAwaitIndexIn(code, { closeIndex, bodyStart, bodyEnd }) {
  if (!/\basync\b/.test(code.slice(closeIndex + 1, bodyStart))) return Infinity;
  const awaitIndex = code.slice(bodyStart, bodyEnd).search(/\bawait\b/);
  return awaitIndex < 0 ? Infinity : bodyStart + awaitIndex;
}

function callerOf(call, scopes) {
  const caller = scopes.find(({ isPassedThrough }) => !isPassedThrough);
  const isNewTurn = call.isStatement && call.start > caller?.firstAwaitIndex;
  return caller?.name && !isNewTurn ? caller : null;
}

function lineReaderOf(code) {
  let line = 1;
  let readUpTo = 0;
  return (index) => {
    line += code.slice(readUpTo, index).split("\n").length - 1;
    readUpTo = index;
    return line;
  };
}

export function dartRecursiveCallsIn(source) {
  const code = withInterpolatedCode(source);
  const partnerByIndex = bracketPartnersIn(code);
  const scopes = scopesIn(code, partnerByIndex);
  const entries = nestedInFrames([...scopes, ...callsIn(code, scopes, partnerByIndex)], ({ isCall, isType, outerFrame }) => !isCall && !(isType && outerFrame));
  const namedFunctions = entries.filter(({ isCall, isType, name }) => !isCall && !isType && CALLABLE_NAME_RE.test(name));
  const labelById = new Map(namedFunctions.map(({ id, name }) => [id, name]));
  const idByKey = new Map(namedFunctions.map(({ id, name, outerFrame }) => [`${outerFrame?.id ?? FILE_ID} ${name}`, id]));
  const staticIds = new Set(namedFunctions.filter(({ isStatic }) => isStatic).map(({ id }) => id));
  const localNamesById = new Map(scopes.filter(({ isType }) => !isType).map((scope) => [scope.id, localNamesOf(code, scope)]));
  const lineAt = lineReaderOf(code);
  const calls = entries.filter(({ isCall }) => isCall).flatMap((call) => {
    const scopesAroundCall = framesAround(call);
    const caller = callerOf(call, scopesAroundCall);
    const targetId = caller && labelById.has(caller.id) ? targetOf(call, scopesAroundCall, { localNamesById, idByKey, staticIds }) : undefined;
    return targetId === undefined ? [] : [{ callerId: caller.id, targetId, line: lineAt(call.start) }];
  });
  return callsInCycles(calls, labelById);
}
