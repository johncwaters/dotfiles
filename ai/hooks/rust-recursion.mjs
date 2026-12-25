import { callsInCycles } from "./call-cycles.mjs";
import { declarationsIn, freeTargetsOf, ownTargetsOf, pathTargetsOf, withoutGenerics } from "./rust-declarations.mjs";
import { isShadowedAt, shadowReachesIn } from "./rust-shadowing.mjs";
import { enclosingOf, nodesOfKinds } from "./rust-syntax.mjs";

const ITERATING_CALL_NAMES = new Set([
  "all", "and_then", "any", "filter", "filter_map", "find", "find_map", "flat_map", "fold", "for_each", "inspect", "is_none_or", "is_some_and", "map", "map_err", "map_or", "map_or_else", "map_while",
  "max_by_key", "min_by_key", "or_else", "partition", "position", "reduce", "retain", "rposition", "scan", "skip_while", "sort_by_key", "take_while", "then", "try_fold", "try_for_each", "unwrap_or_else",
]);
const SPAWNING_CALL_NAMES = new Set(["spawn", "spawn_blocking", "spawn_local"]);
const DEFERRED_KINDS = new Set(["async_block", "closure_expression"]);
const CALLED_ON_SELF_RE = /^\(\s*&?\s*(?:mut\s+)?self\s*[,)]/;

function bareTargetsOf(name, node, context) {
  return isShadowedAt(node, name, context.shadowReaches) ? [] : freeTargetsOf(name, node, context);
}

function targetsOf(calledNode, argumentsText, context) {
  const callee = calledNode.kind() === "generic_function" ? calledNode.field("function") : calledNode;
  if (callee.kind() === "identifier") return bareTargetsOf(callee.text(), callee, context);
  if (callee.kind() === "field_expression") return callee.field("value").kind() === "self" ? ownTargetsOf(callee.field("field").text(), callee, context) : [];
  if (callee.kind() !== "scoped_identifier") return [];
  const functionName = callee.field("name").text();
  const pathNode = callee.field("path");
  const qualified = pathNode?.kind() === "bracketed_type" ? pathNode.children().find((child) => child.kind() === "qualified_type")?.children().filter((child) => child.isNamed()) : null;
  if (qualified) return qualified[0].text() === "Self" ? ownTargetsOf(functionName, callee, context, qualified.at(-1).text()) : [];
  if (!pathNode || pathNode.kind() === "bracketed_type") return [];
  return pathTargetsOf({ segments: withoutGenerics(pathNode.text()).split("::"), functionName, isCalledOnSelf: CALLED_ON_SELF_RE.test(argumentsText) }, callee, context);
}

function lastNameOf(callee) {
  return callee.text().match(/\w+$/)?.[0];
}

function callTargetsOf(callNode, context) {
  const callee = callNode.field("function");
  const argumentsNode = callNode.field("arguments");
  const isIterating = callee.kind() === "field_expression" && ITERATING_CALL_NAMES.has(lastNameOf(callee));
  const callbacks = isIterating ? argumentsNode.children().filter((child) => ["identifier", "scoped_identifier"].includes(child.kind())) : [];
  return [...targetsOf(callee, argumentsNode.text(), context), ...callbacks.flatMap((callback) => targetsOf(callback, "", context))];
}

function pathBefore(tokens, nameIndex) {
  const segments = [];
  for (let index = nameIndex; tokens[index - 1]?.text() === "::" && index >= 2; index -= 2) segments.unshift(tokens[index - 2].text());
  return segments;
}

function macroTargetsIn(tokenTree, context) {
  const tokens = tokenTree.children();
  return tokens.flatMap((token, index) => {
    const argumentsText = tokens[index + 1]?.text() ?? "";
    if (token.kind() !== "identifier" || !argumentsText.startsWith("(")) return [];
    if (tokens[index - 1]?.text() === ".") return tokens[index - 2]?.kind() === "self" && tokens[index - 3]?.text() !== "." ? ownTargetsOf(token.text(), token, context) : [];
    const segments = pathBefore(tokens, index);
    if (segments.length === 0) return bareTargetsOf(token.text(), token, context);
    return pathTargetsOf({ segments, functionName: token.text(), isCalledOnSelf: CALLED_ON_SELF_RE.test(argumentsText) }, token, context);
  });
}

function isDeferred(node, callerNode) {
  for (const ancestor of node.ancestors()) {
    if (ancestor.id() === callerNode.id()) return false;
    const spawningCall = DEFERRED_KINDS.has(ancestor.kind()) ? ancestor.parent()?.parent() : null;
    if (spawningCall?.kind() === "call_expression" && SPAWNING_CALL_NAMES.has(lastNameOf(spawningCall.field("function")))) return true;
  }
  return false;
}

function callsOf(callerNode, declarations) {
  const callerId = callerNode.id();
  const context = { declarations, callerId, shadowReaches: shadowReachesIn(callerNode) };
  return nodesOfKinds(callerNode, ["call_expression", "token_tree"])
    .filter((node) => enclosingOf(node, ["function_item"])?.id() === callerId && !isDeferred(node, callerNode))
    .flatMap((node) => (node.kind() === "token_tree" ? macroTargetsIn(node, context) : callTargetsOf(node, context)).map((targetId) => ({ callerId, targetId, line: node.range().start.line + 1 })));
}

export function rustRecursiveCallsIn(root, filePath) {
  const functionNodes = nodesOfKinds(root, ["function_item"]);
  const declarations = declarationsIn(root, functionNodes, filePath);
  return callsInCycles(functionNodes.flatMap((functionNode) => callsOf(functionNode, declarations)), declarations.labelById);
}
