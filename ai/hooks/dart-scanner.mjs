import { shownLineAt } from "./code-lexer.mjs";
import { bracketPartnersIn, dartFunctionsIn, maskedDart, measuredFunctionsIn, overriddenParameterRanges, partsBetween, wrappingIfOf } from "./dart-functions.mjs";
import { extensionOf } from "./judged-code.mjs";
import { isVagueName } from "./name-scanner.mjs";
import { hasGeneratedHeader, isGeneratedPath, isSizeExemptPath } from "./size-scanner.mjs";
import { isUnclearBinding } from "./unclear-names.mjs";

const LIMITS = [
  { measureOf: ({ lineCount }) => lineCount, max: 60, unit: "lines", isWaivedInTests: true },
  { measureOf: ({ parameters, hasDictatedParameters }) => (hasDictatedParameters ? 0 : parameters.length), max: 5, unit: "parameters" },
  { measureOf: ({ blockDepth }) => blockDepth, max: 4, unit: "nested blocks" },
  { measureOf: ({ complexity }) => complexity, max: 15, unit: "branches (complexity)" },
];
const SEGMENT_TOKEN_RE = new RegExp(String.raw`[;,{}[\]()]|(?<!\.)\.\.(?!\.)|\belse\b|\s\?\s`, "g");
const CALLBACK_TYPE_RE = /\bFunction\s{0,80}(?:<[^()]{0,200}>\s{0,80})?\(/g;
const LABELLED_CONTROL_RE = /Button|(?:Input|Action)Chip/;
const TYPED_BINDING_RE = /(?<![\w$.])(?:(?:late|final|const|required|covariant|static)\s+)*(?<type>[A-Za-z_$][\w$.]*(?:<[^;(){}=]{0,200}>)?)\??\s+(?<name>[a-z_$][\w$]*)\s*(?=[=;,)}\]]|\bin\b)/g;
const KEYWORD_BINDING_RE = /\b(?:final|var|const)\s+(?<name>[a-z_$][\w$]*)\s*(?=[=;]|\bin\b)/g;
const CATCH_BINDING_RE = /\bcatch\s*\(\s*(?<name>\w+)/g;
const LOOP_COUNTER_RE = /\bfor\s*\(\s*(?:var|int)\s+(?<name>[ij])\s*=/g;
const NON_TYPE_WORDS = new Set(["return", "await", "throw", "new", "in", "is", "as", "case", "else", "yield", "import", "export", "part", "library", "extends", "implements", "with", "on", "show", "hide", "get", "set", "final", "var", "const", "late", "required", "static", "enum", "class", "mixin", "extension", "typedef", "void", "operator", "covariant", "external", "abstract", "factory", "default", "do", "assert"]);
const TYPE_BY_NAME = { bool: "bool", int: "int", double: "float", num: "float" };
const OVERRIDE_BEFORE_RE = /@override\s+$/;

export function dartSyntaxFor(filePath) {
  return extensionOf(filePath) === ".dart" && !isGeneratedPath(filePath) ? { isDart: true, isSizeExempt: isSizeExemptPath(filePath) } : null;
}

export function scanDartLimitLines(content, { isSizeExempt }) {
  const source = String(content);
  if (hasGeneratedHeader(source)) return [];
  const code = maskedDart(source);
  return measuredFunctionsIn(code, bracketPartnersIn(code)).flatMap((dartFunction) => LIMITS.flatMap(({ measureOf, max, unit, isWaivedInTests }) => {
    const measure = isWaivedInTests && isSizeExempt ? 0 : measureOf(dartFunction);
    const label = dartFunction.name || "a function literal";
    return measure > max ? Array(measure - max).fill(`${label} has ${measure} ${unit}, the limit is ${max}`) : [];
  }));
}

function chainedTernaryOffsets(code) {
  const ternaryCounts = [0];
  const offsets = [];
  for (const { 0: token, index } of code.matchAll(SEGMENT_TOKEN_RE)) {
    const level = ternaryCounts.length - 1;
    if (token.includes("?")) {
      if (ternaryCounts[level] > 0) offsets.push(index);
      ternaryCounts[level] += 1;
      continue;
    }
    if ("([{".includes(token)) {
      ternaryCounts.push(0);
      continue;
    }
    if (")]}".includes(token) && level > 0) {
      ternaryCounts.pop();
      continue;
    }
    ternaryCounts[level] = 0;
  }
  return offsets;
}

export function scanDartNestingLines(content) {
  const source = String(content);
  if (hasGeneratedHeader(source)) return [];
  const code = maskedDart(source);
  const partnerByIndex = bracketPartnersIn(code);
  const wrappingIfs = dartFunctionsIn(code, partnerByIndex).map((dartFunction) => wrappingIfOf(code, partnerByIndex, dartFunction)).filter((offset) => offset !== null);
  return [...chainedTernaryOffsets(code), ...wrappingIfs].map((offset) => shownLineAt(source, offset));
}

function closureParametersIn(code, partnerByIndex) {
  return dartFunctionsIn(code, partnerByIndex).filter(({ name }) => name === "").flatMap(({ parameters }) => parameters)
    .map(({ start, end }) => ({ index: start + code.slice(start, end).search(/\S/), text: code.slice(start, end).trim() }))
    .filter(({ text }) => /^\w+$/.test(text)).map(({ index, text }) => ({ name: text, index }));
}

function namedBindingsIn(code, pattern) {
  return Array.from(code.matchAll(pattern), ({ 0: found, index, groups }) => ({
    name: groups.name,
    type: TYPE_BY_NAME[groups.type],
    typeName: groups.type,
    index: index + found.lastIndexOf(groups.name),
    isOverride: OVERRIDE_BEFORE_RE.test(code.slice(Math.max(0, index - 40), index)),
  }));
}

function callbackTypeRanges(code, partnerByIndex) {
  return Array.from(code.matchAll(CALLBACK_TYPE_RE), ({ 0: header, index }) => ({ start: index + header.length - 1, end: partnerByIndex.get(index + header.length - 1) ?? 0 }));
}

function bindingsOutside(bindings, ranges) {
  const orderedRanges = ranges.toSorted((left, right) => left.start - right.start);
  let nextRange = 0;
  let coveredUntil = -1;
  return bindings.toSorted((left, right) => left.index - right.index).filter(({ index }) => {
    while (nextRange < orderedRanges.length && orderedRanges[nextRange].start < index) {
      coveredUntil = Math.max(coveredUntil, orderedRanges[nextRange].end);
      nextRange += 1;
    }
    return index >= coveredUntil;
  });
}

export function dartBindingsIn(content) {
  const code = maskedDart(String(content));
  const partnerByIndex = bracketPartnersIn(code);
  const dictatedRanges = [...overriddenParameterRanges(code, partnerByIndex), ...callbackTypeRanges(code, partnerByIndex)];
  const counterIndexes = new Set(namedBindingsIn(code, LOOP_COUNTER_RE).map(({ index }) => index));
  const typed = namedBindingsIn(code, TYPED_BINDING_RE).filter(({ typeName }) => !NON_TYPE_WORDS.has(typeName));
  const bindings = [...typed, ...namedBindingsIn(code, KEYWORD_BINDING_RE), ...namedBindingsIn(code, CATCH_BINDING_RE), ...closureParametersIn(code, partnerByIndex)];
  const bindingByIndex = new Map(bindingsOutside(bindings.filter(({ isOverride }) => !isOverride), dictatedRanges).map((binding) => [binding.index, binding]));
  return [...bindingByIndex.values()].map((binding) => ({ ...binding, isLoopCounter: counterIndexes.has(binding.index) }));
}

export function scanDartNameLines(content) {
  const source = String(content);
  if (hasGeneratedHeader(source)) return [];
  return dartBindingsIn(source)
    .filter((binding) => isVagueName(binding.name, new Set(binding.isLoopCounter ? [binding.name] : [])) || isUnclearBinding(binding))
    .map(({ index }) => shownLineAt(source, index));
}

const DART_BUTTON_RE = /\b[A-Z]\w*Button(?:\.\w+)?(?=\()|\b(?:Button|InputChip|ActionChip)(?=\()/g;
const LABEL_ARGUMENT_RE = /^\s*(?:child|label|text|title|icon)\s*:/;
const DART_LABEL_CHECKS = [
  { reason: "progress word", isStateful: ({ shown }) => /["'](?:Loading|Saving|Submitting|Sending|Deleting|Updating|Creating|Publishing|Processing|Uploading|Analy[sz]ing|Generating|Exporting|Importing|Syncing|Connecting|Committing|Retrying|Fetching|Applying)\b/.test(shown) },
  { reason: "label ternary", isStateful: ({ code }) => /^\s*\w+\s*:[^,(){}[\]]*\s\?\s|\bText\([^(){}[\]]*\s\?\s/.test(code) },
  { reason: "count", isStateful: ({ shown }) => /\$(?:\w*[cC]ount\b|\w*[tT]otal\w*|\{[^{}]*(?:\w*[cC]ount\b|\.length\b|[tT]otal)[^{}]*\})/.test(shown) },
  { reason: "spinner", isStateful: ({ code }) => /\b\w*(?:ProgressIndicator|Spinner|Loader)\(/.test(code) },
];

export function dartButtonsIn(content) {
  const source = String(content);
  if (!LABELLED_CONTROL_RE.test(source)) return [];
  const code = maskedDart(source);
  const partnerByIndex = bracketPartnersIn(code);
  return Array.from(code.matchAll(DART_BUTTON_RE)).flatMap(({ 0: name, index }) => {
    const openIndex = index + name.length;
    const closeIndex = partnerByIndex.get(openIndex);
    if (closeIndex === undefined) return [];
    const labels = partsBetween(code, partnerByIndex, { start: openIndex + 1, end: closeIndex, separator: "," })
      .map(({ start, end }) => ({ code: code.slice(start, end), shown: source.slice(start, end) })).filter((label) => LABEL_ARGUMENT_RE.test(label.code));
    const reason = DART_LABEL_CHECKS.find(({ isStateful }) => labels.some(isStateful))?.reason;
    return reason ? [{ reason, elementText: source.slice(index, closeIndex + 1) }] : [];
  });
}
