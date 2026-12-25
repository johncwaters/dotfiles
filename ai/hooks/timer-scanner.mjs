import { languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { extensionOf } from "./judged-code.mjs";
import { runStepsIn } from "./run-steps.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";

const LONGEST_ARGUMENTS = 600;
const LONGEST_CONDITION = 400;
const LONGEST_LOOK_BACK = 1000;
const LONGEST_WORDS_BEFORE = 80;
const UNIT_WORDS_RE = /\b\w+\s*:(?!:)|\b(?:const|Duration)\b|\bInstant::now\(\)|\b(?:std|core|tokio|time)(?=\.|::)|(?<=::)(?:from_\w+|new\b)|(?<=\.)(?:Second|(?:Milli|Micro|Nano)second|Minute|Hour)\b|\bTimeSpan\b|\bchrono\b|\bU?Int(?:64)?(?=\()|(?<=\.)(?:now|From(?:Milliseconds|Microseconds|Seconds|Minutes|Hours|Days|Ticks)|of(?:Nanos|Millis|Seconds|Minutes|Hours|Days))\b|(?:(?<=\.)|(?=\w+\())\b(?:(?:nano|micro|milli)?seconds|minutes|hours)\b/g;
const UPPERCASE_CONSTANT_RE = /^_*[A-Z][A-Z0-9_]*$/;
const ZERO_LENGTH_RE = /^(?:0+(?:\.0*)?|[\w:.]*\bZERO)$/;
const NUMERIC_CONSTANT_RE = /\b(?:const|final)\s+(?:[\w.]+\s+)?(\w+)(?:\s*:\s*\w+)?\s*=\s*([^;\n]{1,120})/g;
const GO_CONSTANT_BLOCK_RE = /\bconst\s*\(([^()]{1,4000})\)/g;
const GO_BLOCK_CONSTANT_RE = /^[ \t]*(\w+)[ \t]*=[ \t]*([^\n]{1,120})$/gm;
const PARAMETER_LIST_RE = /\(([^()]{0,400})\)(?=[^(){}=;\n]{0,80}(?:=>|\{|:[ \t]*\n))/g;
const PROMISE_OPENING_RE = /\bnew\s+Promise(?:<[^()]{0,80}>)?$/;
const EXECUTOR_RESOLVER_RE = /^\s*(?:async\s+)?(?:function\b\s*)?\(?\s*([\w$]+)/;
const CLOCK_RE = /\b(?:Date|performance|DateTime|Instant|SystemTime|Clock)(?:\.|::)now\(|\bnew\s+Date\(\s*\)|\bprocess\.hrtime\b|\b(?:time|loop)\.time(?:_ns)?\(|\b(?:monotonic|perf_counter)(?:_ns)?\(|\b(?:datetime|timezone)\.(?:now|utcnow)\(|\btime\.(?:Now|Since|Until)\(|\.elapsed(?:\(|Milliseconds|Microseconds)|\b(?:EPOCH)?SECONDS\b|\bdate\s+(?:-u\s+)?["'_]?\+/;
const SHELL_ASSIGNMENT_RE = /^[ \t]*(?:(?:readonly|local|declare -\w+)[ \t]+)?(?<name>[A-Z_][A-Z0-9_]*)=(?<number>["']?\.?\d)?/gm;
const RUBY_TEXT_RE = /^=begin\b[^]*?(?:^=end\b|(?![^]))|^__END__$[^]*/gm;
const UNFINISHED_LENGTH_RE = /[-+*/%,.([{|&<>=?:\\]$/;
const SHELL_LENGTH_RE = /^["']?(?:(?<number>\d*\.?\d+)[smhd]?|\$\{?(?<variable>[A-Z_][A-Z0-9_]*)\}?)["']?(?=[\s;&|)]|$)/;

const parenthesisedHeader = (code, start) => {
  const opening = /^\s*(?:await\s*)?\(/.exec(code.slice(start, start + LONGEST_WORDS_BEFORE));
  return opening ? argumentsAt(code, start + opening[0].length)?.parts.join(",") : undefined;
};
const headerUntil = (terminator) => (code, start) => {
  let depth = 0;
  const header = code.slice(start, start + LONGEST_CONDITION);
  for (const { 0: character, index } of header.matchAll(/[()[\]{}:]/g)) {
    if (depth === 0 && character === terminator) return header.slice(0, index);
    if ("([{".includes(character)) depth++;
    if (")]}".includes(character)) depth--;
  }
  return undefined;
};
const shellHeader = (code, start) => /^[^]*?(?=[;\n]\s*do\b)/.exec(code.slice(start, start + LONGEST_CONDITION))?.[0];

const SCRIPT = {
  timers: /(?<![\w$.])(?:(?:window|globalThis|global|self|timers|timersPromises)\.)?set(?:Timeout|Interval)\s*(?:<[^<>()]*>)?\(/g,
  sleeps: /(?<![\w$])(?:sleep|waitForTimeout|cy\.wait|(?<delay>delay))\(|\bawait\s+(?!(?:window|globalThis|global|self|timers|timersPromises)\.)\w+\.setTimeout\(/g,
  loops: /\b(?:while|for)\b/g,
  headerAt: parenthesisedHeader,
  isTimerAllowed: isComputedWait,
};
const SHELL = { hasShellSleeps: true, loops: /(?<![\w$-])(?:while|until|for)(?=[ \t])/g, headerAt: shellHeader };
const RUN_STEPS = { ...SHELL, language: languageOf("step.sh"), sourcesIn: runStepsIn };
const RULES_BY_EXTENSION = new Map([
  ...[".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts"].map((extension) => [extension, SCRIPT]),
  ...[".sh", ".bash", ".zsh"].map((extension) => [extension, SHELL]),
  ...[".yml", ".yaml"].map((extension) => [extension, RUN_STEPS]),
  [".rb", { sourcesIn: (text) => [text.replace(RUBY_TEXT_RE, "")], sleeps: /(?<![\w.:@$/]|%\w?[([{|<]|\bdef\s)(?:Kernel(?:\.|::))?sleep(?:\(|[ \t]+(?<bareLength>(?:\.?\d|[A-Z(])(?:[^\n;#}](?!(?:if|unless|while|until|end|and|or|rescue)\b))*))/g }],
  [".py", { timers: /\bthreading\.Timer\(|\.call_(?:later|at)\(/g, importedTimers: /(?<![\w.])Timer\(/g, timerImport: /^[ \t]*from[ \t]+threading[ \t]+import\b[^\n]*\bTimer\b/m, sleeps: /(?<!\bdef\s)\bsleep\(/g, loops: /\bwhile\b/g, headerAt: headerUntil(":") }],
  [".rs", { timers: /\btime::interval(?:_at)?\(|(?<![\w.:])interval(?:_at)?\((?=\s*(?:\w+::)*Duration::)/g, sleeps: /(?<!\bfn\s)\bsleep(?:_until)?\(/g, loops: /\bwhile\b/g, headerAt: headerUntil("{") }],
  [".go", { timers: /\btime\.(?:AfterFunc|NewTicker|Tick)\(/g, sleeps: /\btime\.Sleep\(|(?<=(?:^|[{;])[ \t]{0,40})<-time\.After\(/gm, loops: /\bfor\b/g, headerAt: headerUntil("{") }],
  [".dart", { timers: /(?<![\w.])(?:async\.)?Timer(?:\.periodic)?\(/g, sleeps: /\bFuture(?:<[^<>()]*>)?\.delayed\(|(?<![\w.])sleep\(/g, loops: /\b(?:while|for)\b/g, headerAt: parenthesisedHeader }],
  ...[".kt", ".kts"].map((extension) => [extension, { sleeps: /\b(?:Thread|TimeUnit\.\w+)\.sleep\(|(?<![\w.]|\bfun\s)delay\(/g, loops: /\b(?:while|for)\b/g, headerAt: parenthesisedHeader }]),
  [".swift", { timers: /\bTimer\.(?:scheduledTimer|publish)\(|\.asyncAfter\(/g, sleeps: /\b(?:Thread|Task)\.sleep\(/g, loops: /\b(?:while|for)\b/g, headerAt: headerUntil("{") }],
  [".gd", { timers: /\bcreate_timer\(|\bTimer\.new\(/g, sleeps: /\bOS\.delay_[mu]sec\(/g, loops: /\bwhile\b/g, headerAt: headerUntil(":") }],
  ...[".java", ".cs", ".c", ".h", ".cc", ".cpp", ".hpp"].map((extension) => [extension, { sleeps: /\b(?:Thread|TimeUnit\.\w+)\.[sS]leep\(|\bTask\.Delay\(|(?<![\w.:]|\bint\s)u?sleep\(|\bsleep_for\(/g, loops: /\b(?:while|for)\b/g, headerAt: parenthesisedHeader }]),
]);
const SHELL_COMMAND_START = "(?:^|[\n;&|({!)]|\\b(?:do|then|else|if|while|until|exec|command|time))[ \t]{0,80}";
const SHELL_SLEEP_RE = new RegExp(`(?<=${SHELL_COMMAND_START})sleep[ \t]+`, "g");

function argumentsAt(code, start) {
  const text = code.slice(start, start + LONGEST_ARGUMENTS);
  const cuts = [-1];
  let depth = 0;
  for (const { 0: character, index } of text.matchAll(/[()[\]{},]/g)) {
    if (character === "," && depth === 0) cuts.push(index);
    if ("([{".includes(character)) depth++;
    if (")]}".includes(character)) depth--;
    if (depth >= 0) continue;
    return { parts: cuts.map((cut, position) => text.slice(cut + 1, cuts[position + 1] ?? index).trim()), end: start + index + 1 };
  }
  return null;
}

function isFixedLength(length, constantNames) {
  const words = length?.replace(UNIT_WORDS_RE, "").match(/(?<![\w$])[A-Za-z_$][\w$]*/g) ?? [];
  return words.every((word) => UPPERCASE_CONSTANT_RE.test(word) || constantNames.has(word));
}

function constantNamesIn(code) {
  const declarations = [
    ...code.matchAll(NUMERIC_CONSTANT_RE),
    ...[...code.matchAll(GO_CONSTANT_BLOCK_RE)].flatMap(([, block]) => [...block.matchAll(GO_BLOCK_CONSTANT_RE)]),
  ];
  const noConstants = new Set();
  const names = new Set(declarations.filter(([, , value]) => /\d/.test(value) && isFixedLength(value.replace(/\bas\s+const\b/, ""), noConstants)).map(([, name]) => name));
  if (names.size === 0) return names;
  for (const [, parameters] of code.matchAll(PARAMETER_LIST_RE)) for (const word of parameters.match(/\w+/g) ?? []) names.delete(word);
  return names;
}

function enclosingResolver(code, index) {
  let depth = 0;
  for (let position = index - 1; position >= Math.max(0, index - LONGEST_LOOK_BACK); position--) {
    if (")]}".includes(code[position])) depth++;
    if (!"([{".includes(code[position])) continue;
    if (depth > 0) {
      depth--;
      continue;
    }
    if (code[position] !== "(" || !PROMISE_OPENING_RE.test(code.slice(Math.max(0, position - LONGEST_WORDS_BEFORE), position))) continue;
    return EXECUTOR_RESOLVER_RE.exec(code.slice(position + 1, position + LONGEST_WORDS_BEFORE))?.[1];
  }
  return undefined;
}

function isComputedWait(code, { index, 0: call }, { parts: [callback, length] }, constantNames) {
  if (call.includes("setInterval")) return false;
  const isPromiseForm = length === undefined || length === "undefined" || length === "";
  if (isPromiseForm) return callback !== "" && !callback.includes("=>") && !isFixedLength(callback, constantNames);
  if (isFixedLength(length, constantNames)) return false;
  if (/^(?:[\w$]+\.)*resolve$/.test(callback)) return true;
  const resolver = enclosingResolver(code, index);
  return resolver !== undefined && (callback === resolver || callback.includes(`${resolver}(`));
}

function isDeclaration(code, index, callArguments) {
  if (/\bfunction\s+$/.test(code.slice(Math.max(0, index - LONGEST_WORDS_BEFORE), index))) return true;
  const following = /^\s*([{:])/.exec(code.slice(callArguments.end, callArguments.end + LONGEST_WORDS_BEFORE))?.[1];
  return following === "{" || (following === ":" && (callArguments.parts[0] === "" || /^[\w$]+\??\s*:/.test(callArguments.parts[0])));
}

function isRefusedTimer(code, call, { isTimerAllowed }, constantNames) {
  const callArguments = argumentsAt(code, call.index + call[0].length);
  if (!isTimerAllowed || !callArguments) return true;
  return !isDeclaration(code, call.index, callArguments) && !isTimerAllowed(code, call, callArguments, constantNames);
}

function isConstantSleep(code, { index, 0: call, groups }, constantNames) {
  const wordsBefore = code.slice(Math.max(0, index - LONGEST_WORDS_BEFORE), index);
  if (groups?.delay && !/(?:\bawait\s|\breturn\s|=>|[[,])\s*(?:\w+\.)?$/.test(wordsBefore)) return false;
  const length = groups?.bareLength?.trim() ?? argumentsAt(code, index + call.length)?.parts[0] ?? "";
  if (UNFINISHED_LENGTH_RE.test(length)) return false;
  return length !== "" && !ZERO_LENGTH_RE.test(length) && isFixedLength(length, constantNames);
}

function numericShellVariablesIn(source) {
  const assignments = [...source.matchAll(SHELL_ASSIGNMENT_RE)].map(({ groups }) => groups);
  const names = new Set(assignments.map(({ name }) => name));
  for (const { name, number } of assignments) if (number === undefined) names.delete(name);
  return names;
}

function isConstantShellSleep(source, { index, 0: call }, numericVariables) {
  const { number, variable } = SHELL_LENGTH_RE.exec(source.slice(index + call.length, index + call.length + LONGEST_WORDS_BEFORE))?.groups ?? {};
  if (number !== undefined) return Number(number) > 0;
  return numericVariables.has(variable);
}

function readsClock(text, { index, 0: keyword }, headerAt) {
  const header = headerAt(text, index + keyword.length) ?? "";
  if (keyword !== "for") return CLOCK_RE.test(header);
  const parts = header.split(";");
  if (parts.length > 1) return CLOCK_RE.test(parts[1]);
  return !/\b(?:in|of|range)\b|:/.test(header) && CLOCK_RE.test(header);
}

export function timerSyntaxFor(filePath) {
  const rules = RULES_BY_EXTENSION.get(extensionOf(filePath));
  return rules && !isGeneratedPath(filePath) ? { language: languageOf(filePath), ...rules } : null;
}

function timerLinesOf(text, syntax) {
  const source = syntax.hasShellSleeps ? text.replaceAll("\\\n", "  ") : text;
  const code = maskNonCode(source, syntax.language);
  const constantNames = constantNamesIn(code);
  const matchesOf = (pattern) => (pattern ? [...code.matchAll(pattern)] : []);
  const importedTimers = syntax.timerImport?.test(code) ? matchesOf(syntax.importedTimers) : [];
  const timers = [...matchesOf(syntax.timers), ...importedTimers].filter((call) => isRefusedTimer(code, call, syntax, constantNames));
  const sleeps = matchesOf(syntax.sleeps).filter((call) => isConstantSleep(code, call, constantNames));
  const numericVariables = syntax.hasShellSleeps ? numericShellVariablesIn(source) : new Set();
  const shellSleeps = syntax.hasShellSleeps ? matchesOf(SHELL_SLEEP_RE).filter((call) => isConstantShellSleep(source, call, numericVariables)) : [];
  const clockLoops = matchesOf(syntax.loops).filter((loop) => readsClock(syntax.hasShellSleeps ? source : code, loop, syntax.headerAt));
  return [...timers, ...sleeps, ...shellSleeps, ...clockLoops]
    .sort((first, second) => first.index - second.index)
    .map(({ index }) => shownLineAt(source, index));
}

export function scanTimerLines(content, syntax) {
  const text = String(content);
  if (hasGeneratedHeader(text)) return [];
  return (syntax.sourcesIn?.(text) ?? [text]).flatMap((source) => timerLinesOf(source, syntax));
}
