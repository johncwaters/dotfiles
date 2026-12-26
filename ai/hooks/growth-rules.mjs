import { functionSizeSyntaxFor, scanExcessFunctionLines } from "./lint-engines.mjs";

export const GROWTH_RULES = [
  {
    name: "functionLength",
    title: "Function-size guard",
    syntaxFor: functionSizeSyntaxFor,
    scanLines: scanExcessFunctionLines,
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

export function judgeFor(rule, filePath) {
  const syntax = rule.syntaxFor(filePath);
  return syntax ? { rule, syntax } : null;
}

export function growthBetween({ rule, syntax }, before, after) {
  const beforeLines = rule.scanLines(before, syntax);
  const afterLines = rule.scanLines(after, syntax);
  const samples = linesOnlyInAfter(beforeLines, afterLines);
  return { added: Math.min(afterLines.length - beforeLines.length, samples.length), samples };
}

export function growthReasonLines(rule, addedCount, samples) {
  return [`Why: ${rule.why(addedCount)}:`, ...[...new Set(samples)].slice(0, 3).map((sample) => `  ${sample.trim().slice(0, 100)}`), ...rule.fixLines];
}
