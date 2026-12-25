import { boundPatternsOf, enclosingOf, nodesOfKinds } from "./rust-syntax.mjs";

const HOLDER_KINDS = ["parameter", "closure_parameters", "let_declaration", "for_expression", "match_pattern", "let_condition", "use_declaration"];

const startOf = (node) => node.range().start.index;
const endOf = (node) => node.range().end.index;
const wholeOf = (node) => [startOf(node), endOf(node)];

const REACH_BY_KIND = {
  parameter: (holder) => wholeOf(holder.parent().parent()),
  closure_parameters: (holder) => wholeOf(holder.parent()),
  let_declaration: (holder) => [endOf(holder), endOf(holder.parent())],
  for_expression: (holder) => wholeOf(holder.field("body")),
  match_pattern: (holder) => [endOf(boundPatternsOf(holder)[0]), endOf(holder.parent())],
  let_condition: (holder) => {
    const branch = enclosingOf(holder, ["if_expression", "while_expression", "match_arm"]);
    return [endOf(holder), endOf(branch?.field("consequence") ?? branch?.field("body") ?? branch ?? holder)];
  },
  use_declaration: (holder) => (holder.parent().kind() === "block" ? wholeOf(holder.parent()) : [0, 0]),
};

export function shadowReachesIn(functionNode) {
  const reaches = nodesOfKinds(functionNode, HOLDER_KINDS).flatMap((holder) => {
    const nameNodes = boundPatternsOf(holder).flatMap((pattern) => nodesOfKinds(pattern, ["identifier", "shorthand_field_identifier"]));
    return nameNodes.length > 0 ? nameNodes.map((nameNode) => ({ name: nameNode.text(), reach: REACH_BY_KIND[holder.kind()](holder) })) : [];
  });
  return Map.groupBy(reaches, ({ name }) => name);
}

export function isShadowedAt(node, name, shadowReaches) {
  const position = startOf(node);
  return (shadowReaches.get(name) ?? []).some(({ reach: [start, end] }) => position >= start && position < end);
}
