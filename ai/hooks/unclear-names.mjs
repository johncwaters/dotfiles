import { languageNameOf, parsedRootOf } from "./syntax-scanner.mjs";

const ABBREVIATIONS = new Set(["cnt", "idx", "btn", "msg", "err", "ctx", "cfg", "num", "arr", "fn", "cb", "req", "opts", "prev", "curr", "cur", "evt", "el", "elem", "tok", "impl", "mgr"]);
const ASSERTION_WORDS = new Set([
  "is", "are", "was", "were", "has", "have", "had", "can", "could", "should", "will", "would", "does", "did", "do", "must",
  "carries", "exists",
]);
const THIRD_PERSON_VERB_RE = /^\w{2,}[^s]s$/;
const UNITLESS_DURATION_RE = /(?:^|_|[a-z])(?:timeout|delay|duration|interval|ttl|elapsed|latency|cooldown|debounce)$/i;
const NUMBER_VALUE_RE = /^-?\d[\d_.]*(?:\s*[*+/-]\s*\d[\d_.]*)*$/;
const TYPE_BY_ANNOTATION = { boolean: "bool", number: "int" };
const COMPARISON_OPERATORS = new Set(["===", "!==", "==", "!=", "<", "<=", ">", ">=", "in", "instanceof"]);
const LOGICAL_OPERATORS = new Set(["&&", "||"]);
const LITERAL_KINDS = new Set(["true", "false", "number"]);
const UNTYPED_BINDING_KINDS = ["variable_declarator", "assignment_pattern"];
const TYPED_BINDING_KINDS = ["variable_declarator", "required_parameter", "optional_parameter"];
const CALLABLE_TYPE_KINDS = new Set(["function_type", "constructor_type", "call_signature", "method_signature", "function_signature", "abstract_method_signature"]);

function wordsOf(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/[_$]+/g, " ").toLowerCase().trim().split(/\s+/);
}

export function isShortened(name) {
  return wordsOf(name).some((word) => ABBREVIATIONS.has(word));
}

function isAssertion(words) {
  return THIRD_PERSON_VERB_RE.test(words[0]) || words.some((word) => ASSERTION_WORDS.has(word));
}

export function isUnclearBinding({ name, type }) {
  if (type === "bool") return !isAssertion(wordsOf(name));
  return (type === "int" || type === "float") && UNITLESS_DURATION_RE.test(name);
}

function isPlainlyBoolean(node) {
  if (node.kind() === "true" || node.kind() === "false") return true;
  const operator = node.field("operator")?.text();
  return (node.kind() === "unary_expression" && operator === "!") || (node.kind() === "binary_expression" && COMPARISON_OPERATORS.has(operator));
}

function operandsWithin(value) {
  const operands = [];
  const pending = [value];
  while (pending.length > 0) {
    const node = pending.pop();
    if (node.kind() === "parenthesized_expression") pending.push(...node.children().filter((child) => child.isNamed() && child.kind() !== "comment"));
    if (node.kind() === "binary_expression" && LOGICAL_OPERATORS.has(node.field("operator")?.text())) pending.push(node.field("left"), node.field("right"));
    if (node.kind() !== "parenthesized_expression" && !LOGICAL_OPERATORS.has(node.field("operator")?.text())) operands.push(node);
  }
  return operands;
}

function typeOf(binding, value) {
  const annotation = binding.field("type")?.text().replace(/^:\s*/, "");
  if (annotation) return TYPE_BY_ANNOTATION[annotation];
  if (!value) return undefined;
  if (operandsWithin(value).every(isPlainlyBoolean)) return "bool";
  return NUMBER_VALUE_RE.test(value.text()) ? "int" : undefined;
}

function isDictatedElsewhere(binding, value) {
  if (CALLABLE_TYPE_KINDS.has(binding.parent()?.parent()?.kind())) return true;
  if (binding.kind() === "assignment_pattern") return binding.parent()?.kind() !== "formal_parameters";
  return binding.parent()?.parent()?.kind() === "export_statement" && LITERAL_KINDS.has(value?.kind());
}

export function fieldNamesIn(content, filePath) {
  const root = parsedRootOf(content, filePath);
  const fields = root?.findAll({ rule: { kind: languageNameOf(filePath) === "JavaScript" ? "field_definition" : "public_field_definition" } }) ?? [];
  return fields.map((field) => field.field("name") ?? field.field("property")).filter(Boolean)
    .map((nameNode) => ({ name: nameNode.text(), lineIndex: nameNode.range().start.line }));
}

export function scanUnclearBindingLines(content, filePath) {
  const root = parsedRootOf(content, filePath);
  if (!root) return [];
  const bindingKinds = languageNameOf(filePath) === "JavaScript" ? UNTYPED_BINDING_KINDS : TYPED_BINDING_KINDS;
  const contentLines = String(content).split("\n");
  return root.findAll({ rule: { any: bindingKinds.map((kind) => ({ kind })) } }).flatMap((binding) => {
    const nameNode = binding.field("name") ?? binding.field("pattern") ?? binding.field("left");
    const value = binding.field("value") ?? binding.field("right");
    if (nameNode?.kind() !== "identifier" || !isUnclearBinding({ name: nameNode.text(), type: typeOf(binding, value) })) return [];
    if (isDictatedElsewhere(binding, value)) return [];
    return [contentLines[nameNode.range().start.line].trim()];
  });
}
