const VAGUE_NAMES = new Set(["data", "tmp", "temp", "info", "result", "res", "val", "obj"]);
const LOOP_COUNTER_NAMES = new Set(["i", "j"]);
const ABBREVIATIONS = new Set(["cnt", "idx", "btn", "msg", "err", "ctx", "cfg", "num", "arr", "fn", "cb", "req", "opts", "prev", "curr", "cur", "evt", "el", "elem", "tok", "impl", "mgr"]);
const ASSERTION_WORDS = new Set([
  "is", "are", "was", "were", "has", "have", "had", "can", "could", "should", "will", "would", "does", "did", "do", "must",
  "carries", "exists",
]);
const THIRD_PERSON_VERB_RE = /^\w{2,}[^s]s$/;
const UNITLESS_DURATION_RE = /(?:^|_|[a-z])(?:timeout|delay|duration|interval|ttl|elapsed|latency|cooldown|debounce)$/i;

function wordsOf(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/[_$]+/g, " ").toLowerCase().trim().split(/\s+/);
}

function isShortened(name) {
  return wordsOf(name).some((word) => ABBREVIATIONS.has(word));
}

function isAssertion(words) {
  return THIRD_PERSON_VERB_RE.test(words[0]) || words.some((word) => ASSERTION_WORDS.has(word));
}

export function isVagueName(name, loopCounters) {
  if (VAGUE_NAMES.has(name) || isShortened(name)) return true;
  if (name.length !== 1 || name === "_" || name === "$") return false;
  return !(LOOP_COUNTER_NAMES.has(name) && loopCounters.has(name));
}

export function isUnclearBinding({ name, type }) {
  if (type === "bool") return !isAssertion(wordsOf(name));
  return (type === "int" || type === "float") && UNITLESS_DURATION_RE.test(name);
}
