const OWNER_KINDS = new Set(["impl_item", "trait_item"]);
const COMMENT_KINDS = new Set(["line_comment", "block_comment", "attribute_item"]);
const BODY_OWNER_KINDS = ["function_item", "closure_expression", "for_expression", "while_expression", "loop_expression"];
const FEWEST_WRAPPED_STATEMENTS = 3;

export function nodesOfKinds(root, kinds) {
  return root.findAll({ rule: { any: kinds.map((kind) => ({ kind })) } });
}

export function enclosingOf(node, kinds) {
  return node.ancestors().find((ancestor) => kinds.includes(ancestor.kind()));
}

export function boundPatternsOf(holder) {
  if (holder.kind() === "use_declaration") return [holder];
  if (holder.kind() === "closure_parameters") return holder.children().filter((child) => child.isNamed() && child.kind() !== "parameter");
  const pattern = holder.kind() === "match_pattern" ? holder.children().find((child) => child.isNamed()) : holder.field("pattern");
  return pattern ? [pattern] : [];
}

export function ownerOf(functionNode) {
  const owner = functionNode.parent()?.parent();
  return owner && OWNER_KINDS.has(owner.kind()) ? owner : null;
}

export function isTraitImplementation(owner) {
  return owner?.kind() === "impl_item" && Boolean(owner.field("trait"));
}

function statementsIn(block) {
  return block.children().filter((child) => child.isNamed() && !COMMENT_KINDS.has(child.kind()))
    .map((statement) => (statement.kind() === "expression_statement" ? statement.children()[0] : statement));
}

function wrappingIfsOf(bodyOwner) {
  const block = bodyOwner.field("body");
  if (block?.kind() !== "block") return [];
  const statements = statementsIn(block);
  const last = statements.at(-1);
  if (last?.kind() !== "if_expression" || last.field("alternative")) return [];
  if (statementsIn(last.field("consequence")).length < FEWEST_WRAPPED_STATEMENTS) return [];
  return statements.slice(0, -1).every((statement) => statement.kind() === "let_declaration") ? [last] : [];
}

export function rustNestingNodesIn(root) {
  return nodesOfKinds(root, BODY_OWNER_KINDS).flatMap(wrappingIfsOf);
}
