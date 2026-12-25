import { callsInCycles } from "./call-cycles.mjs";
import { entryOf, framesAround, nestedInFrames } from "./nested-frames.mjs";

const NAMED_FUNCTION_KINDS = new Set(["function_declaration", "method_declaration"]);
const CALL_KINDS = new Set(["call_expression", "type_conversion_expression"]);
const FRAME_KINDS = [...NAMED_FUNCTION_KINDS, "func_literal", "go_statement"];
const ITERATING_CALL_RE = /(?:^|\W)(?:(?:Each|Filter|ForEach|Inspect|Iterate|Map|Range|Visit|Walk)(?:[A-Z]\w*)?|(?:Contains|Delete|Index|Sort|SortStable)Func|Do|Slice|SliceStable)$/;
const SCOPE_KINDS = new Set(["block", "for_statement", "if_statement", "expression_switch_statement", "type_switch_statement", "expression_case", "type_case", "default_case", "communication_case", "func_literal"]);
const LOCAL_DECLARATION_KINDS = ["short_var_declaration", "var_spec", "const_spec", "range_clause", "receive_statement", "type_switch_statement", "parameter_declaration", "variadic_parameter_declaration"];

function nodesOfKinds(root, kinds) {
  return root?.findAll({ rule: { any: kinds.map((kind) => ({ kind })) } }) ?? [];
}

function receiverOf(methodNode) {
  const receiver = methodNode.field("receiver")?.children().find((child) => child.kind() === "parameter_declaration");
  return { name: receiver?.field("name")?.text(), typeName: receiver?.field("type")?.text().match(/\w+/)?.[0] };
}

function assignedNameOf(literalNode) {
  const values = literalNode.parent();
  const assignment = values?.parent();
  if (values?.kind() !== "expression_list" || assignment?.kind() !== "assignment_statement") return null;
  const targets = assignment.field("left").children().filter((child) => child.isNamed());
  const target = targets[values.children().filter((child) => child.isNamed()).findIndex((child) => child.id() === literalNode.id())];
  return target?.kind() === "identifier" ? target.text() : null;
}

function namesDeclaredBy(declaration) {
  const left = declaration.field("left") ?? declaration.field("alias");
  const nameNodes = left ? left.children() : declaration.children();
  return nameNodes.filter((child) => child.kind() === "identifier").map((child) => child.text());
}

function declaredNamesIn(functionNode) {
  return new Set(nodesOfKinds(functionNode, LOCAL_DECLARATION_KINDS).flatMap(namesDeclaredBy));
}

function replacedRangesOf(name, body) {
  const redeclarations = nodesOfKinds(body, LOCAL_DECLARATION_KINDS).filter((declaration) => namesDeclaredBy(declaration).includes(name));
  return redeclarations.map((declaration) => {
    const scope = SCOPE_KINDS.has(declaration.kind()) ? declaration : declaration.ancestors().find((ancestor) => SCOPE_KINDS.has(ancestor.kind()));
    return { start: declaration.range().start.index, end: scope.range().end.index };
  });
}

function declarationsIn(root) {
  const declarations = { labelById: new Map(), idByKey: new Map(), localNamesById: new Map(), receiverById: new Map() };
  for (const node of nodesOfKinds(root, ["function_declaration", "method_declaration"])) {
    const name = node.field("name").text();
    const receiver = node.kind() === "method_declaration" ? receiverOf(node) : { typeName: "" };
    declarations.labelById.set(node.id(), name);
    declarations.receiverById.set(node.id(), { ...receiver, replacedRanges: receiver.name ? replacedRangesOf(receiver.name, node.field("body")) : [] });
    declarations.idByKey.set(`${receiver.typeName}.${name}`, node.id());
    declarations.localNamesById.set(node.id(), declaredNamesIn(node));
  }
  for (const node of nodesOfKinds(root, ["func_literal"])) {
    const name = assignedNameOf(node);
    if (name === null) continue;
    declarations.labelById.set(node.id(), name);
    declarations.localNamesById.set(node.id(), declaredNamesIn(node));
  }
  return declarations;
}

function isRunLater(node) {
  if (node.kind() === "go_statement") return true;
  const parent = node.parent();
  if (parent?.kind() === "call_expression") return false;
  const receivingCall = parent?.kind() === "argument_list" ? parent.parent() : null;
  return !ITERATING_CALL_RE.test(receivingCall?.field("function")?.text() ?? "");
}

function calleeOf(callNode) {
  const callee = callNode.kind() === "type_conversion_expression" ? callNode.field("type") : callNode.field("function");
  const isGeneric = callee.kind() === "generic_type" || callee.kind() === "index_expression";
  return isGeneric ? callee.children()[0] : callee;
}

function targetOf({ node, start }, namedFrames, declarations) {
  const callee = calleeOf(node);
  const outerFunction = namedFrames.at(-1).node;
  if (callee.kind() === "identifier" || callee.kind() === "type_identifier") {
    const name = callee.text();
    const literal = namedFrames.slice(0, -1).find(({ id }) => declarations.labelById.get(id) === name);
    if (literal) return declarations.localNamesById.get(literal.id).has(name) ? null : literal.id;
    return declarations.localNamesById.get(outerFunction.id()).has(name) ? null : declarations.idByKey.get(`.${name}`);
  }
  if (callee.kind() !== "selector_expression") return null;
  const { name: receiverName, typeName, replacedRanges } = declarations.receiverById.get(outerFunction.id());
  const isReplaced = replacedRanges.some((range) => range.start < start && start < range.end);
  const isOnReceiver = !isReplaced && callee.field("operand").kind() === "identifier" && callee.field("operand").text() === receiverName;
  return isOnReceiver ? declarations.idByKey.get(`${typeName}.${callee.field("field").text()}`) : null;
}

function resolvedCallOf(call, deferredIds, declarations) {
  const frames = framesAround(call);
  const namedFrames = frames.filter(({ id }) => declarations.labelById.has(id));
  if (!NAMED_FUNCTION_KINDS.has(namedFrames.at(-1)?.kind)) return [];
  const callerId = namedFrames[0].id;
  if (frames.slice(0, frames.indexOf(namedFrames[0])).some(({ id }) => deferredIds.has(id))) return [];
  const targetId = targetOf(call, namedFrames, declarations);
  return targetId === null || targetId === undefined ? [] : [{ callerId, targetId, line: call.line }];
}

export function goRecursiveCallsIn(root) {
  const declarations = declarationsIn(root);
  const entries = nestedInFrames(nodesOfKinds(root, [...FRAME_KINDS, ...CALL_KINDS]).map(entryOf), ({ kind }) => FRAME_KINDS.includes(kind));
  const deferredIds = new Set(entries.filter(({ kind, node }) => (kind === "func_literal" || kind === "go_statement") && isRunLater(node)).map(({ id }) => id));
  const calls = entries.filter(({ kind }) => CALL_KINDS.has(kind)).flatMap((call) => resolvedCallOf(call, deferredIds, declarations));
  return callsInCycles(calls, declarations.labelById);
}
