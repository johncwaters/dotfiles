const LOOP_KINDS = ["for_statement", "for_in_statement"];
const CONDITION_LOOP_KINDS = new Set(["while_statement", "do_statement"]);
const ALL_LOOP_KINDS = new Set([...LOOP_KINDS, ...CONDITION_LOOP_KINDS]);
const CHANGE_KINDS = ["assignment_expression", "augmented_assignment_expression", "update_expression"];
const STEP_KINDS = new Set(["augmented_assignment_expression", "update_expression"]);
const EXIT_KINDS = ["return_statement", "throw_statement", "break_statement"];
const BREAKABLE_KINDS = new Set([...ALL_LOOP_KINDS, "switch_statement"]);
const GUARD_KINDS = new Set(["if_statement", "switch_statement"]);
const EMPTY_VALUES = new Set(["null", "undefined"]);
const HARMLESS_CALLEE_RE = /^(?:console|Math|Object|Array|JSON|String|Number|Boolean)\b/;
const FUNCTION_KINDS = new Set(["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition"]);
const CHANGING_CONDITION_KINDS = ["call_expression", "member_expression", "subscript_expression", ...CHANGE_KINDS];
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

function rangeOf(node) {
  const { start, end } = node.range();
  return { start: start.index, end: end.index };
}

function isWithin(inner, outer) {
  return inner.start >= outer.start && inner.end <= outer.end;
}

function rangesOfKinds(root, kinds) {
  return nodesOfKinds(root, kinds).map(rangeOf);
}

function closestLoopAround(tryNode) {
  const closest = tryNode.ancestors().find((ancestor) => ALL_LOOP_KINDS.has(ancestor.kind()) || FUNCTION_KINDS.has(ancestor.kind()));
  return CONDITION_LOOP_KINDS.has(closest?.kind()) ? closest : null;
}

function conditionNamesOf(loop) {
  const condition = loop.field("condition");
  return nodesOfKinds(condition, CHANGING_CONDITION_KINDS).length > 0 ? new Set() : new Set(nodesOfKinds(condition, ["identifier"]).map((nameNode) => nameNode.text()));
}

function awaitedNamesOf(loop) {
  const condition = loop.field("condition");
  const negated = nodesOfKinds(condition, ["unary_expression"]).filter((node) => node.field("operator").text() === "!").map((node) => node.field("argument"));
  const compared = nodesOfKinds(condition, ["binary_expression"]).filter((node) => /^===?$/.test(node.field("operator").text()))
    .map((node) => [node.field("left"), node.field("right")]).filter((sides) => sides.some((side) => EMPTY_VALUES.has(side.text()))).flat();
  return new Set([...negated, ...compared].map((node) => node.text()));
}

function firstRiskIn(tryBody, isInInnerFunction, conditionNames) {
  const isHarmless = (call) => HARMLESS_CALLEE_RE.test(call.field("function").text()) || conditionNames.has(call.field("function").field("object")?.text());
  const awaits = rangesOfKinds(tryBody, ["await_expression"]);
  const calls = nodesOfKinds(tryBody, ["call_expression"]).filter((call) => !isHarmless(call)).map(rangeOf);
  const [risks] = [awaits, calls].map((ranges) => ranges.filter((range) => !isInInnerFunction(range))).filter((ranges) => ranges.length > 0);
  return risks ? Math.min(...risks.map(({ start }) => start)) : Infinity;
}

function guardsOf(node, tryBody) {
  return node.ancestors().filter((ancestor) => GUARD_KINDS.has(ancestor.kind()) && isWithin(rangeOf(ancestor), rangeOf(tryBody)));
}

function attemptIn(tryNode, loop) {
  const tryBody = tryNode.field("body");
  const innerFunctions = rangesOfKinds(loop.field("body"), [...FUNCTION_KINDS]);
  const isInInnerFunction = (range) => innerFunctions.some((inner) => isWithin(range, inner));
  const conditionNames = conditionNamesOf(loop);
  const [firstStatement, nextStatement] = tryBody.children().filter((child) => child.isNamed() && child.kind() !== "comment");
  return {
    loop, tryBody, tryRange: rangeOf(tryBody), isInInnerFunction, conditionNames, awaitedNames: awaitedNamesOf(loop),
    riskIndex: firstRiskIn(tryBody, isInInnerFunction, conditionNames),
    advancingRange: nextStatement === undefined ? null : rangeOf(firstStatement),
    steppedNames: new Set(changesIn(loop.field("body")).filter((change) => STEP_KINDS.has(change.kind())).flatMap(targetNamesOf)),
  };
}

function needsSuccess(change, { tryBody, tryRange, awaitedNames, riskIndex, advancingRange }) {
  const range = rangeOf(change);
  if (!isWithin(range, tryRange) || STEP_KINDS.has(change.kind()) || range.end <= riskIndex) return false;
  const isAwaited = targetNamesOf(change).some((name) => awaitedNames.has(name));
  return isAwaited || !((advancingRange && isWithin(range, advancingRange)) || guardsOf(change, tryBody).length > 0);
}

function functionsAround(node) {
  return node.ancestors().filter((ancestor) => FUNCTION_KINDS.has(ancestor.kind()));
}

function changesInFunctions(root) {
  const declaredNamesById = new Map();
  for (const declarator of nodesOfKinds(root, ["variable_declarator"])) {
    const functionId = functionsAround(declarator)[0]?.id();
    declaredNamesById.set(functionId, [...(declaredNamesById.get(functionId) ?? []), ...namesIn(declarator.field("name"))]);
  }
  const namesById = new Map(Array.from(declaredNamesById, ([functionId, names]) => [functionId, new Set(names)]));
  return changesIn(root).flatMap((change) => {
    const functions = functionsAround(change);
    if (functions.length === 0) return [];
    const declaringFunctionOf = (name) => functions.find((outer) => namesById.get(outer.id())?.has(name));
    return targetNamesOf(change).map((name) => ({ name, functionRange: rangeOf(functions[0]), scopeRange: rangeOf(declaringFunctionOf(name) ?? root) }));
  });
}

function isChangedElsewhere({ conditionNames, loop }, functionChanges) {
  const loopRange = rangeOf(loop);
  return functionChanges.some(({ name, functionRange, scopeRange }) => conditionNames.has(name) && !isWithin(loopRange, functionRange) && isWithin(loopRange, scopeRange));
}

function endsOnlyInside(attempt) {
  const { loop, conditionNames } = attempt;
  const changes = changesIn(loop.field("body")).filter((change) => targetNamesOf(change).some((name) => conditionNames.has(name)));
  const changedNames = new Set(changes.flatMap(targetNamesOf));
  return [...conditionNames].every((name) => changedNames.has(name)) && changes.every((change) => needsSuccess(change, attempt));
}

function leavesLoop(exitNode, loop) {
  if (exitNode.kind() !== "break_statement" || exitNode.field("label")) return true;
  return exitNode.ancestors().find((ancestor) => BREAKABLE_KINDS.has(ancestor.kind()))?.id() === loop.id();
}

function isReachedAfterFailure(exitNode, { tryBody, tryRange, awaitedNames, riskIndex, steppedNames }) {
  const range = rangeOf(exitNode);
  if (!isWithin(range, tryRange)) return true;
  if (exitNode.kind() === "throw_statement") return false;
  const guards = guardsOf(exitNode, tryBody);
  const guardNames = guards.flatMap((guard) => nodesOfKinds(guard.field("condition"), ["identifier"])).map((nameNode) => nameNode.text());
  return range.end <= riskIndex || guardNames.some((name) => steppedNames.has(name)) || (guards.length > 0 && awaitedNames.size === 0);
}

function canLeaveAfterFailure(attempt) {
  const { loop, isInInnerFunction } = attempt;
  const processExits = nodesOfKinds(loop.field("body"), ["call_expression"]).filter((call) => call.field("function").text() === "process.exit");
  const exits = [...nodesOfKinds(loop.field("body"), EXIT_KINDS), ...processExits].filter((exitNode) => !isInInnerFunction(rangeOf(exitNode)) && leavesLoop(exitNode, loop));
  return exits.some((exitNode) => isReachedAfterFailure(exitNode, attempt));
}

function uncappedAttemptOf(tryNode) {
  const loop = tryNode.field("handler") ? closestLoopAround(tryNode) : null;
  const attempt = loop ? attemptIn(tryNode, loop) : null;
  return !attempt || attempt.conditionNames.size === 0 || !endsOnlyInside(attempt) || canLeaveAfterFailure(attempt) ? [] : [attempt];
}

export function uncappedRetriesIn(root) {
  const attempts = nodesOfKinds(root, ["try_statement"]).flatMap(uncappedAttemptOf);
  if (attempts.length === 0) return [];
  const functionChanges = changesInFunctions(root);
  const lines = new Set(attempts.filter((attempt) => !isChangedElsewhere(attempt, functionChanges)).map(({ loop }) => loop.range().start.line + 1));
  return Array.from(lines, (line) => ({ rule: "house(no-uncapped-retry)", line, message: "the loop ends only when its try succeeds; count the attempts and stop at a cap" }));
}
