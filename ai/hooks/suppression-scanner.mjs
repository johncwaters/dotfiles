import { enclosingBracketIndexBefore, languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { emptyCatchOffsetsOf } from "./empty-catch.mjs";
import { extensionOf } from "./judged-code.mjs";
import { isTestPath } from "./size-scanner.mjs";

const SUPPRESSION_DIRECTIVE_RE = new RegExp(String.raw`@ts-(?:ignore|expect-error|nocheck)\b|\b(?:eslint|oxlint|tslint)-disable\b|\beslint\s+[\w/@-]+\s*:\s*(?:off|0)\b|\b(?:biome|deno-lint)-ignore\b|#\s*noqa\b|#\s*(?:type|pyright|ty):\s*ignore\b|\bpylint:\s*disable\b|\/\/\s*nolint\b|\bshellcheck\s+disable=|\brubocop:\s*disable\b|@(?:file:)?Suppress(?:Warnings)?\b|#!?\[(?:cfg_attr\([^\]]{0,200}?,\s*)?(?:allow|expect)\(|#\[ignore\b|\bsuppress\(\s*(?:Base)?Exception\s*[,)]|#pragma\s+warning\s+disable\b`, "g");
const FOCUSED_OR_SKIPPED_TEST_RE = new RegExp(String.raw`(?:^|[^\w$])(?:it|test|describe|context|suite)(?:\.\w+)*\.(?:only|skip|skipIf|todo)\b|(?:^|[^\w$.])(?:x(?:it|test|describe)|f(?:it|describe))\s*\(|@pytest\.mark\.(?:skip|skipif|xfail)\b|@unittest\.skip\w*\b`, "gm");
const TEST_OPTION_RE = /[{,]\s*(?:only|skip|todo)\s*:(?!\s*false\b)/g;
const LITERAL_SKIP_RE = /^[{,]\s*(?:only|skip)\s*:\s*true\b/;
const TEST_CALL_RE = /(?:^|[^\w$.])(?:it|test|describe|context|suite|group|testWidgets)(?:\.\w+)*\s*$/;
const LONGEST_TEST_CALL = 20000;

const BRACED_CATCH_EXTENSIONS = new Set([".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts", ".dart", ".kt", ".kts", ".swift", ".java", ".cs", ".scala"]);

export function suppressionSyntaxFor(filePath) {
  const language = languageOf(filePath);
  return language && { language, canSwallowErrors: BRACED_CATCH_EXTENSIONS.has(extensionOf(filePath)), isTestFile: isTestPath(filePath) };
}

function lastOffsetOf({ index, 0: found }) {
  return index + found.length - 1;
}

function isInTestCall(code, optionIndex) {
  const bracketIndex = enclosingBracketIndexBefore(code, optionIndex + 1, LONGEST_TEST_CALL);
  const callIndex = code[bracketIndex] === "{" ? enclosingBracketIndexBefore(code, bracketIndex, LONGEST_TEST_CALL) : bracketIndex;
  return code[callIndex] === "(" && TEST_CALL_RE.test(code.slice(Math.max(0, callIndex - 80), callIndex));
}

function skippedTestOffsetsIn(text, source, language) {
  const skippedCalls = [...text.matchAll(FOCUSED_OR_SKIPPED_TEST_RE)];
  if (source.search(TEST_OPTION_RE) < 0) return skippedCalls.map(lastOffsetOf);
  const code = maskNonCode(source, language);
  const skippingOptions = [...code.matchAll(TEST_OPTION_RE)].filter(({ index }) => LITERAL_SKIP_RE.test(code.slice(index, index + 200)) || isInTestCall(code, index));
  return [...skippedCalls, ...skippingOptions].map(lastOffsetOf);
}

export function scanSuppressionLines(content, { language, canSwallowErrors, isTestFile }) {
  const source = String(content);
  const text = maskNonCode(source, language, { isKeepingComments: true });
  const directives = [...text.matchAll(SUPPRESSION_DIRECTIVE_RE)].map(lastOffsetOf);
  const skippedTests = isTestFile ? skippedTestOffsetsIn(text, source, language) : [];
  const emptyCatches = canSwallowErrors && /\bcatch\b|\bon\b/.test(source) ? emptyCatchOffsetsOf(maskNonCode(source, language)) : [];
  return [...directives, ...skippedTests, ...emptyCatches].map((offset) => shownLineAt(source, offset));
}
