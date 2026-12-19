import path from "node:path";
import {
  buttonLabelSyntaxFor, elseSyntaxFor, fixedSleepSyntaxFor, scanCommentLines, scanElseLines, scanFixedSleepLines,
  scanStatefulButtonLines, scanSuppressionLines, scanUseEffectLines, statefulButtonReason, suppressionSyntaxFor,
  syntaxFor, useEffectSyntaxFor,
} from "./comment-scanner.mjs";
import { functionSizeSyntaxFor, scanExcessFunctionLines } from "./lint-engines.mjs";
import { namingSyntaxFor, scanVagueNameLines } from "./name-scanner.mjs";
import { isPathOwned } from "./repo-ownership.mjs";
import { fileSizeSyntaxFor, scanExcessFileLines } from "./size-scanner.mjs";

function shownSample(sample) {
  return sample.trim().slice(0, 100);
}

function shownButton(sample) {
  return `${statefulButtonReason(sample)}: ${sample.replace(/\s+/g, " ").trim().slice(0, 140)}`;
}

export const GROWTH_RULES = [
  {
    name: "else",
    title: "No-else guard",
    syntaxFor: elseSyntaxFor,
    scanLines: scanElseLines,
    why: (addedCount) => `it adds ${addedCount} net-new else statement(s)`,
    fixLines: [
      "Fix: invert the condition and return, continue, break, or throw early; replace else-if chains with guard clauses, a lookup map, or a switch with early returns.",
      "Ternaries, Rust let-else, Python for/while/try/except else, and Ruby begin/rescue else are exempt.",
    ],
  },
  {
    name: "useEffect",
    title: "No-useEffect guard",
    syntaxFor: useEffectSyntaxFor,
    scanLines: scanUseEffectLines,
    why: (addedCount) => `it adds ${addedCount} net-new useEffect or useLayoutEffect call(s)`,
    fixLines: [
      "Fix: compute derived values during render (useMemo only if measured slow); run side effects in the event handler that causes them; fetch through the app's data layer or loader; subscribe to external stores with useSyncExternalStore; reset state with a key.",
      "Existing calls are not counted; there is no escape comment.",
    ],
  },
  {
    name: "buttonLabels",
    title: "Button-label guard",
    syntaxFor: buttonLabelSyntaxFor,
    scanLines: scanStatefulButtonLines,
    showSample: shownButton,
    why: (addedCount) => `it adds ${addedCount} button(s) whose label carries state`,
    fixLines: [
      "Fix: give the control one constant action label; disable it while busy and render the spinner, progress text, count, or outcome as a sibling outside the button.",
      "Existing buttons are not counted; there is no escape comment.",
    ],
  },
  {
    name: "fixedSleeps",
    title: "No-fixed-sleep guard",
    syntaxFor: fixedSleepSyntaxFor,
    scanLines: scanFixedSleepLines,
    needsSample: true,
    why: (addedCount) => `it adds ${addedCount} net-new fixed-delay wait(s) followed by an assertion, which pass on a fast machine and flake on a slow runner`,
    fixLines: [
      "Fix: await the operation itself or a signal it emits (the promise it returns, an event, a recorded call resolving a deferred), then assert.",
      "Sleeps inside while/for poll loops and existing sleeps are not counted; there is no escape comment.",
    ],
  },
  {
    name: "suppressions",
    title: "Suppression guard",
    syntaxFor: suppressionSyntaxFor,
    scanLines: scanSuppressionLines,
    why: (addedCount) => `it adds ${addedCount} net-new check suppression(s), empty catch handler(s), or focused or skipped test(s)`,
    fixLines: [
      "Fix: find the root cause of the lint, type, or test failure and fix it instead of silencing the check; handle, report, or rethrow a caught error.",
      "A workaround a real upstream blocker forces passes when the suppression's own line links the upstream issue (an http(s) URL) and names the removal trigger.",
    ],
  },
  {
    name: "comments",
    title: "No-comments guard",
    syntaxFor,
    scanLines: scanCommentLines,
    isOwnedOnly: true,
    why: (addedCount) => `it adds ${addedCount} net-new comment line(s)`,
    fixLines: [
      "Fix: delete the comment(s) and put the intent into names and structure instead.",
      "JSDoc @tag lines with their /** and */ delimiters, and the shebang line, are exempt; rewriting or deleting existing comments always passes.",
      "If a why-comment is genuinely load-bearing (external anchor, cross-file invariant), ask the operator to add it themselves.",
    ],
  },
  {
    name: "vagueNames",
    title: "Naming guard",
    syntaxFor: namingSyntaxFor,
    scanLines: scanVagueNameLines,
    isOwnedOnly: true,
    why: (addedCount) => `it adds ${addedCount} net-new binding(s) named data, tmp, temp, info, result, res, val, obj, or a single letter`,
    fixLines: [
      "Fix: name what the value is in domain words (remainingRetryBudget, parsedInvoice); i and j pass only as for-loop counters, _ passes as a discard and $ as a framework handle.",
      "Destructured names pass, since they mirror the source's own field names.",
    ],
  },
  {
    name: "fileLength",
    title: "File-size guard",
    syntaxFor: fileSizeSyntaxFor,
    scanLines: scanExcessFileLines,
    isOwnedOnly: true,
    hasMeasuredSamples: true,
    why: (addedCount) => `it adds ${addedCount} net-new line(s) past the file limit`,
    fixLines: [
      "Fix: move one whole responsibility into its own file, named for what it does; numbered or leftover pieces only hide the size.",
      "An oversized file may shrink or stay the same size; tests and generated files are exempt.",
    ],
  },
  {
    name: "functionLength",
    title: "Function-size guard",
    syntaxFor: functionSizeSyntaxFor,
    scanLines: scanExcessFunctionLines,
    isOwnedOnly: true,
    isEditOnly: true,
    hasMeasuredSamples: true,
    why: (addedCount) => `it grows functions by ${addedCount} past the limit of 60 lines, or 50 statements in Python`,
    fixLines: [
      "Fix: extract a step that has its own name and few inputs; a helper that needs most of the caller's locals is the wrong cut.",
      "An oversized function may shrink or stay the same size; tests and generated files are exempt.",
    ],
  },
];

export function isRuleInScope(rule, filePath) {
  return !rule.isOwnedOnly || isPathOwned(path.resolve(filePath));
}

export function growthReasonLines(rule, addedCount, samples) {
  const showSample = rule.showSample ?? shownSample;
  return [`Why: ${rule.why(addedCount)}:`, ...[...new Set(samples)].slice(0, 3).map((sample) => `  ${showSample(sample)}`), ...rule.fixLines];
}
