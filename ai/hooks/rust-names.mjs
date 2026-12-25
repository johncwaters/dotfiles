import { boundPatternsOf, isTraitImplementation, nodesOfKinds, ownerOf } from "./rust-syntax.mjs";

const BOOLEAN_OPERATORS = new Set(["==", "!=", "<", "<=", ">", ">=", "&&", "||"]);
const NUMBER_LITERAL_KINDS = new Set(["integer_literal", "float_literal"]);
const NEGATIVE_LITERAL_RE = /^-\s*[\d._a-z]+$/;
const NUMBER_TYPE_RE = /^(?:[iu](?:8|16|32|64|128|size)|f32|f64)$/;
const PATTERN_HOLDER_KINDS = ["let_declaration", "parameter", "for_expression", "let_condition", "match_pattern", "closure_parameters"];
const NAMED_ITEM_KINDS = ["function_item", "function_signature_item", "const_item", "static_item"];

function isBinding(nameNode) {
  if (!/^[a-z_]/.test(nameNode.text())) return false;
  const holder = nameNode.parent();
  return holder?.kind() !== "scoped_identifier" && holder?.field("type")?.id() !== nameNode.id();
}

function bindingNodesIn(holder) {
  return boundPatternsOf(holder).flatMap((pattern) => nodesOfKinds(pattern, ["identifier"])).filter(isBinding);
}

function isWrapped(valueNode) {
  return valueNode.kind() === "parenthesized_expression" || (valueNode.kind() === "unary_expression" && valueNode.children()[0].text() === "!");
}

function inferredTypeOf(valueNode) {
  let innerNode = valueNode;
  while (innerNode && isWrapped(innerNode)) innerNode = innerNode.children().find((child) => child.isNamed());
  if (innerNode?.kind() === "boolean_literal") return "bool";
  if (innerNode?.kind() === "binary_expression") return BOOLEAN_OPERATORS.has(innerNode.field("operator")?.text()) ? "bool" : undefined;
  return NUMBER_LITERAL_KINDS.has(innerNode?.kind()) || (innerNode?.kind() === "unary_expression" && NEGATIVE_LITERAL_RE.test(innerNode.text())) ? "int" : undefined;
}

function typeOf(holder) {
  const annotation = holder.field("type")?.text();
  if (annotation) return NUMBER_TYPE_RE.test(annotation) ? "int" : annotation;
  const value = holder.kind() === "let_declaration" ? holder.field("value") : null;
  return value ? inferredTypeOf(value) : undefined;
}

export function rustBindingsIn(root) {
  const items = nodesOfKinds(root, NAMED_ITEM_KINDS).filter((item) => !isTraitImplementation(ownerOf(item)))
    .map((item) => ({ nameNode: item.field("name"), type: item.kind().startsWith("function") ? undefined : typeOf(item), isLoopCounter: false }));
  const patterns = nodesOfKinds(root, PATTERN_HOLDER_KINDS).flatMap((holder) => bindingNodesIn(holder).map((nameNode) => ({
    nameNode,
    type: holder.field("pattern")?.id() === nameNode.id() ? typeOf(holder) : undefined,
    isLoopCounter: holder.kind() === "for_expression",
  })));
  const bindingByStart = new Map([...items, ...patterns].map((binding) => [binding.nameNode.range().start.index, binding]));
  return [...bindingByStart.values()].map(({ nameNode, type, isLoopCounter }) => ({ name: nameNode.text(), type, isLoopCounter, lineIndex: nameNode.range().start.line }));
}
