import { dartButtonsIn, dartSyntaxFor, scanDartButtonLines, scanDartLimitLines, scanDartNameLines, scanDartNestingLines } from "./dart-scanner.mjs";
import { judgedCodeOf, judgedPathOf } from "./judged-code.mjs";
import { functionSizeSyntaxFor, scanExcessFunctionLines } from "./lint-engines.mjs";
import { endlessLoopSyntaxFor, scanPatternLines } from "./pattern-scanner.mjs";
import { fileSizeSyntaxFor, scanExcessFileLines } from "./size-scanner.mjs";
import { nestingSyntaxFor, scanNestingLines } from "./syntax-scanner.mjs";

function shownSample(sample) {
  return sample.trim().slice(0, 100);
}

function shownButton(sample) {
  return `${dartButtonsIn(sample)[0]?.reason}: ${sample.replace(/\s+/g, " ").trim().slice(0, 140)}`;
}

function coveringDart(rule, scanDartLines) {
  return {
    ...rule,
    syntaxFor: (filePath) => dartSyntaxFor(filePath) ?? rule.syntaxFor(filePath),
    scanLines: (content, syntax) => (syntax.isDart ? scanDartLines : rule.scanLines)(content, syntax),
  };
}

export const GROWTH_RULES = [
  {
    name: "buttonLabels",
    title: "Button-label guard",
    syntaxFor: dartSyntaxFor,
    scanLines: scanDartButtonLines,
    isReadingWholeFile: true,
    showSample: shownButton,
    why: (addedCount) => `it adds ${addedCount} button(s) whose label carries state`,
    fixLines: [
      "Fix: give the control one constant action label; disable it while busy and render the spinner, progress text, count, or outcome as a sibling outside the button.",
      "Existing buttons are not counted; there is no escape comment.",
    ],
  },
  {
    name: "vagueNames",
    title: "Naming guard",
    syntaxFor: dartSyntaxFor,
    scanLines: scanDartNameLines,
    why: (addedCount) => `it adds ${addedCount} net-new binding(s) with a vague or shortened name, a boolean that asserts nothing, or a duration without its unit`,
    fixLines: [
      "Fix: name what the value is in domain words (remainingRetryBudget, parsedInvoice); i and j pass only as for-loop counters, _ passes as a discard and $ as a framework handle.",
      "Write words out (error, previousEntry, request); start a boolean with is, has, can, or should (isSettled); end a duration in its unit (timeoutMs, delay_seconds).",
      "Destructured names pass, since they mirror the source's own field names.",
    ],
  },
  coveringDart({
    name: "nesting",
    title: "No-nesting guard",
    syntaxFor: nestingSyntaxFor,
    scanLines: scanNestingLines,
    isJudgedAlone: true,
    why: (addedCount) => `it adds ${addedCount} net-new nested ternary branch(es)`,
    fixLines: [
      "Fix: replace a ternary inside a ternary with a lookup map or a named function that returns early.",
    ],
  }, scanDartNestingLines),
  {
    name: "endlessLoops",
    title: "Endless-loop guard",
    syntaxFor: endlessLoopSyntaxFor,
    scanLines: scanPatternLines,
    why: (addedCount) => `it adds ${addedCount} net-new loop(s) with no end condition`,
    fixLines: [
      "Fix: iterate the collection, stream, or async iterator that feeds the loop, put the real end condition in the header, or cap the attempts.",
    ],
  },
  {
    name: "fileLength",
    title: "File-size guard",
    syntaxFor: fileSizeSyntaxFor,
    scanLines: scanExcessFileLines,
    isReadingWholeFile: true,
    isJudgedAlone: true,
    hasMeasuredSamples: true,
    why: (addedCount) => `it adds ${addedCount} net-new line(s) past the file limit`,
    fixLines: [
      "Fix: move one whole responsibility into its own file, named for what it does; numbered or leftover pieces only hide the size.",
      "An oversized file may shrink or stay the same size; tests and generated files are exempt.",
    ],
  },
  {
    name: "dartLimits",
    title: "Dart function guard",
    syntaxFor: dartSyntaxFor,
    scanLines: scanDartLimitLines,
    isJudgedAlone: true,
    hasMeasuredSamples: true,
    why: (addedCount) => `it grows Dart functions by ${addedCount} past a limit`,
    fixLines: [
      "Fix: extract a widget class or a function that has its own name and few inputs, return early, or replace branches with a map or a switch expression.",
      "An oversized function may shrink or stay the same size; constructors may take any number of parameters, and tests any number of lines.",
    ],
  },
  {
    name: "functionLength",
    title: "Function-size guard",
    syntaxFor: functionSizeSyntaxFor,
    scanLines: scanExcessFunctionLines,
    isReadingWholeFile: true,
    isJudgedAlone: true,
    isEditOnly: true,
    hasMeasuredSamples: true,
    why: (addedCount) => `it grows functions by ${addedCount} past the limit of 60 lines, or 50 statements in Python`,
    fixLines: [
      "Fix: extract a step that has its own name and few inputs; a helper that needs most of the caller's locals is the wrong cut.",
      "An oversized function may shrink or stay the same size; tests and generated files are exempt.",
    ],
  },
];

function linesOnlyInAfter(beforeLines, afterLines) {
  const unmatchedBefore = new Map();
  for (const line of beforeLines) unmatchedBefore.set(line, (unmatchedBefore.get(line) ?? 0) + 1);
  return afterLines.filter((line) => {
    const remainingCount = unmatchedBefore.get(line) ?? 0;
    unmatchedBefore.set(line, remainingCount - 1);
    return remainingCount <= 0;
  });
}

export function judgeFor(rule, filePath, wholeContent) {
  const syntax = rule.syntaxFor(rule.isReadingWholeFile ? filePath : judgedPathOf(filePath, wholeContent));
  return syntax ? { rule, filePath, syntax } : null;
}

export function growthBetween({ rule, filePath, syntax }, before, after) {
  const [judgedBefore, judgedAfter] = rule.isReadingWholeFile ? [before, after] : [before, after].map((content) => judgedCodeOf(filePath, content));
  const beforeLines = rule.scanLines(judgedBefore, syntax);
  const afterLines = rule.scanLines(judgedAfter, syntax);
  const samples = linesOnlyInAfter(beforeLines, afterLines);
  return { added: Math.min(afterLines.length - beforeLines.length, samples.length), samples };
}

export function growthReasonLines(rule, addedCount, samples) {
  const showSample = rule.showSample ?? shownSample;
  return [`Why: ${rule.why(addedCount)}:`, ...[...new Set(samples)].slice(0, 3).map((sample) => `  ${showSample(sample)}`), ...rule.fixLines];
}
