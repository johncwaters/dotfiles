import { commentSyntaxFor, everyCommentLine, markupCommentSyntaxFor, scanCommentLines, scanMarkupCommentLines } from "./comment-lines.mjs";
import { buttonLabelSyntaxFor, scanStatefulButtonLines, statefulButtonReason } from "./button-labels.mjs";
import { dartSyntaxFor, scanDartLimitLines, scanDartNameLines, scanDartNestingLines } from "./dart-scanner.mjs";
import { elseSyntaxFor, scanElseLines } from "./else-scanner.mjs";
import { judgedCodeOf, judgedPathOf } from "./judged-code.mjs";
import { functionSizeSyntaxFor, scanExcessFunctionLines } from "./lint-engines.mjs";
import { namingSyntaxFor, scanVagueNameLines } from "./name-scanner.mjs";
import { effectHookSyntaxFor, endlessLoopSyntaxFor, looseTypeSyntaxFor, riskyRustSyntaxFor, scanLooseTypeLines, scanPatternLines } from "./pattern-scanner.mjs";
import { fileSizeSyntaxFor, scanExcessFileLines } from "./size-scanner.mjs";
import { scanSuppressionLines, suppressionSyntaxFor } from "./suppression-scanner.mjs";
import { nestingSyntaxFor, scanNestingLines } from "./syntax-scanner.mjs";
import { scanTimerLines, timerSyntaxFor } from "./timer-scanner.mjs";

function shownSample(sample) {
  return sample.trim().slice(0, 100);
}

function shownButton(sample) {
  return `${statefulButtonReason(sample)}: ${sample.replace(/\s+/g, " ").trim().slice(0, 140)}`;
}

function coveringDart(rule, scanDartLines) {
  return {
    ...rule,
    syntaxFor: (filePath) => dartSyntaxFor(filePath) ?? rule.syntaxFor(filePath),
    scanLines: (content, syntax) => (syntax.isDart ? scanDartLines : rule.scanLines)(content, syntax),
  };
}

const COMMENT_FIX = "Fix: delete the comment(s) and put the intent into names and structure instead.";

export const GROWTH_RULES = [
  {
    name: "else",
    title: "No-else guard",
    syntaxFor: elseSyntaxFor,
    scanLines: scanElseLines,
    why: (addedCount) => `it adds ${addedCount} net-new else statement(s)`,
    fixLines: [
      "Fix: invert the condition and return, continue, break, or throw early; replace else-if chains with guard clauses, a lookup map, or a switch with early returns.",
      "The happy path runs straight down: if (deck.isEmpty) return; then the work.",
      "Ternaries, Rust let-else, one plain Rust if-else value, Python for/while/try/except else, Ruby begin/rescue else, Swift guard, and a Kotlin when branch or value are exempt.",
    ],
  },
  {
    name: "useEffect",
    title: "No-useEffect guard",
    syntaxFor: effectHookSyntaxFor,
    scanLines: scanPatternLines,
    why: (addedCount) => `it adds ${addedCount} net-new effect hook call(s)`,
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
    isReadingWholeFile: true,
    showSample: shownButton,
    why: (addedCount) => `it adds ${addedCount} button(s) whose label carries state`,
    fixLines: [
      "Fix: give the control one constant action label; disable it while busy and render the spinner, progress text, count, or outcome as a sibling outside the button.",
      "Existing buttons are not counted; there is no escape comment.",
    ],
  },
  {
    name: "timers",
    title: "No-timer guard",
    syntaxFor: timerSyntaxFor,
    scanLines: scanTimerLines,
    why: (addedCount) => `it adds ${addedCount} net-new timer(s), constant sleep(s), or loop(s) that read the clock, which guess when something happens and break when the guess is wrong`,
    fixLines: [
      "Fix: await the event itself: the promise the operation returns, an emitted event, a file watch, transitionend, a process exit, or in a test a recorded call resolving a deferred.",
      "To bound an outside call, pass it a deadline: AbortSignal.timeout, a client's timeout option, asyncio.timeout, or timeout(1). To retry one, cap the attempts and await a length the other side or a backoff sets.",
      "A schedule nothing emits, such as a heartbeat, belongs to the platform's scheduler; with none, stop and report it. Existing timers are not counted.",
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
      "Blocked by a real upstream bug: change how the code uses the dependency, or stop and report the issue; no link or reason excuses a suppression.",
    ],
  },
  {
    name: "comments",
    title: "No-comments guard",
    syntaxFor: commentSyntaxFor,
    scanLines: scanCommentLines,
    scanKnownLines: everyCommentLine,
    why: (addedCount) => `it adds ${addedCount} net-new comment line(s)`,
    fixLines: [
      COMMENT_FIX,
      "A comment after code counts too. JSDoc @tag lines with their /** and */ delimiters, licence headers, the shebang, generated files, and directives a tool reads are exempt; rewriting or deleting existing comments always passes.",
    ],
  },
  {
    name: "markupComments",
    title: "No-comments guard",
    syntaxFor: markupCommentSyntaxFor,
    scanLines: scanMarkupCommentLines,
    isReadingWholeFile: true,
    why: (addedCount) => `it adds ${addedCount} net-new comment line(s)`,
    fixLines: [COMMENT_FIX, "Licence headers, conditional comments, server includes, and one-word placeholders a build fills in are exempt."],
  },
  coveringDart({
    name: "vagueNames",
    title: "Naming guard",
    syntaxFor: namingSyntaxFor,
    scanLines: scanVagueNameLines,
    isJudgedAlone: true,
    why: (addedCount) => `it adds ${addedCount} net-new binding(s) with a vague or shortened name, a boolean that asserts nothing, or a duration without its unit`,
    fixLines: [
      "Fix: name what the value is in domain words (remainingRetryBudget, parsedInvoice); i and j pass only as for-loop counters, _ passes as a discard and $ as a framework handle.",
      "Write words out (error, previousEntry, request); start a boolean with is, has, can, or should (isSettled); end a duration in its unit (timeoutMs, delay_seconds).",
      "Destructured names pass, since they mirror the source's own field names.",
    ],
  }, scanDartNameLines),
  {
    name: "looseTypes",
    title: "No-any guard",
    syntaxFor: looseTypeSyntaxFor,
    scanLines: scanLooseTypeLines,
    why: (addedCount) => `it adds ${addedCount} net-new any type(s) or double cast(s) through unknown, which switch the type checker off for every value they touch`,
    fixLines: [
      "Fix: write the real type, a generic parameter, or a Protocol; for a value from outside, take unknown (object in Python) and narrow it with a check or a schema.",
    ],
  },
  coveringDart({
    name: "nesting",
    title: "No-nesting guard",
    syntaxFor: nestingSyntaxFor,
    scanLines: scanNestingLines,
    isJudgedAlone: true,
    why: (addedCount) => `it adds ${addedCount} net-new nested ternary branch(es) or bodies wrapped whole in one if`,
    fixLines: [
      "Fix: invert the condition and return or continue first (if (deck.isEmpty) return;), then write the work unindented.",
      "Replace a ternary inside a ternary with a lookup map or a named function that returns early.",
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
    name: "riskyRust",
    title: "Rust safety guard",
    syntaxFor: riskyRustSyntaxFor,
    scanLines: scanPatternLines,
    why: (addedCount) => `it adds ${addedCount} net-new unsafe block(s), macro definition(s), unbounded channel(s), or deliberate leak(s)`,
    fixLines: [
      "Fix: use the safe API or a maintained crate that wraps it; write a function or a generic instead of macro_rules!; give the channel a capacity; let ownership drop the value.",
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
  const samples = linesOnlyInAfter(rule.scanKnownLines?.(judgedBefore, syntax) ?? beforeLines, afterLines);
  return { added: Math.min(afterLines.length - beforeLines.length, samples.length), samples };
}

export function growthReasonLines(rule, addedCount, samples) {
  const showSample = rule.showSample ?? shownSample;
  return [`Why: ${rule.why(addedCount)}:`, ...[...new Set(samples)].slice(0, 3).map((sample) => `  ${showSample(sample)}`), ...rule.fixLines];
}
