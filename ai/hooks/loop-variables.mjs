const LOOP_KINDS = ["for_statement", "for_in_statement"];
const CHANGE_KINDS = ["assignment_expression", "augmented_assignment_expression", "update_expression"];
const NAME_KINDS = new Set(["identifier", "shorthand_property_identifier_pattern"]);

function nodesOfKinds(root, kinds) {
  return root?.findAll({ rule: { any: kinds.map((kind) => ({ kind })) } }) ?? [];
}

function namesIn(target) {
  const names = [];
  const waiting = target ? [target] : [];
  while (waiting.length > 0) {
    const node = waiting.pop();
    if (NAME_KINDS.has(node.kind())) names.push(node.text());
    waiting.push(...assignedPartsOf(node));
  }
  return names;
}

function assignedPartsOf(node) {
  switch (node.kind()) {
    case "array_pattern":
    case "object_pattern":
    case "rest_pattern":
    case "parenthesized_expression":
    case "non_null_expression":
      return node.children();
    case "assignment_pattern":
    case "object_assignment_pattern":
      return [node.field("left")];
    case "pair_pattern":
      return [node.field("value")];
    default:
      return [];
  }
}

function targetNamesOf(change) {
  return namesIn(change.field("left") ?? change.field("argument"));
}

function loopVariableNamesOf(loop) {
  if (loop.kind() === "for_in_statement") return loop.field("kind")?.text() === "let" ? namesIn(loop.field("left")) : [];
  const declaredNames = nodesOfKinds(loop.field("initializer"), ["variable_declarator"]).flatMap((declarator) => namesIn(declarator.field("name")));
  const steppedNames = new Set(nodesOfKinds(loop.field("increment"), CHANGE_KINDS).flatMap(targetNamesOf));
  return declaredNames.filter((name) => steppedNames.has(name));
}

function changesIn(body) {
  const nestedLoops = nodesOfKinds(body, ["for_in_statement"]).filter((loop) => !loop.field("kind"));
  return [...nodesOfKinds(body, CHANGE_KINDS), ...nestedLoops];
}

export function overwrittenLoopVariablesIn(root) {
  return nodesOfKinds(root, LOOP_KINDS).flatMap((loop) => {
    const loopNames = new Set(loopVariableNamesOf(loop));
    if (loopNames.size === 0) return [];
    return changesIn(loop.field("body")).flatMap((change) => targetNamesOf(change).filter((name) => loopNames.has(name))
      .map((name) => ({ rule: "house(no-loop-variable-reassign)", line: change.range().start.line + 1, message: `${name} is a loop variable; give the new value its own name or iterate the right items` })));
  });
}
