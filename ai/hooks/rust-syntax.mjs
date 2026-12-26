const OWNER_KINDS = new Set(["impl_item", "trait_item"]);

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
