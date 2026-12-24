import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { npmGlobalRoots } from "./validate-file.mjs";

const MAX_FUNCTIONS_PER_FILE = 2000;
const LANGUAGE_NAME_BY_EXTENSION = {
  ".js": "JavaScript", ".jsx": "JavaScript", ".mjs": "JavaScript", ".cjs": "JavaScript",
  ".ts": "TypeScript", ".mts": "TypeScript", ".cts": "TypeScript", ".tsx": "Tsx",
  ".vue": "TypeScript", ".svelte": "TypeScript", ".astro": "TypeScript",
};
const COMPONENT_SCRIPT_PATTERNS = { ".vue": /<script\b[^>]*>([\s\S]*?)<\/script>/gi, ".svelte": /<script\b[^>]*>([\s\S]*?)<\/script>/gi, ".astro": /^---\r?\n([\s\S]*?)\r?\n---|<script\b[^>]*>([\s\S]*?)<\/script>/gi };
const FUNCTION_KINDS = ["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition"];
const DECLARED_FUNCTION_KINDS = new Set(["function_declaration", "generator_function_declaration"]);
const MEMBER_HOLDER_KINDS = new Set(["public_field_definition", "field_definition", "pair"]);
const CLASS_KINDS_BY_LANGUAGE = { JavaScript: ["class_declaration", "class"], TypeScript: ["class_declaration", "abstract_class_declaration", "class"], Tsx: ["class_declaration", "abstract_class_declaration", "class"] };
const CLASS_KINDS = new Set(Object.values(CLASS_KINDS_BY_LANGUAGE).flat());
const WRAPPER_KINDS = new Set(["parenthesized_expression", "as_expression", "satisfies_expression", "non_null_expression"]);
const BOUND_NAME_KINDS = ["identifier", "shorthand_property_identifier_pattern"];
const ITERATING_CALL_NAMES = new Set(["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "reduce", "reduceRight"]);
const FIELD_KIND_BY_LANGUAGE = { JavaScript: "field_definition", TypeScript: "public_field_definition", Tsx: "public_field_definition" };
const FIELD_KINDS = new Set(Object.values(FIELD_KIND_BY_LANGUAGE));
const THIS_BINDER_KINDS = new Set([...FUNCTION_KINDS.filter((kind) => kind !== "arrow_function"), ...FIELD_KINDS, "class_static_block"]);
const FRAME_KINDS = new Set([...FUNCTION_KINDS, ...THIS_BINDER_KINDS]);
const DEFERRING_CALL_NAMES = new Set(["setTimeout", "setInterval", "setImmediate", "queueMicrotask", "nextTick", "requestAnimationFrame", "requestIdleCallback", "addEventListener"]);
const MEMBER_NAME_KINDS = new Set(["property_identifier", "private_property_identifier"]);
const anyKind = (kinds) => ({ rule: { any: kinds.map((kind) => ({ kind })) } });

function loadParser() {
  const packagePath = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, "@ast-grep", "napi")).find((candidate) => fs.existsSync(candidate));
  return packagePath ? createRequire(import.meta.url)(packagePath) : null;
}

function nestedEntriesOf(root, languageName) {
  const kinds = [...FUNCTION_KINDS, FIELD_KIND_BY_LANGUAGE[languageName], "class_static_block", ...CLASS_KINDS_BY_LANGUAGE[languageName], "for_in_statement", "variable_declarator", "call_expression"];
  const entries = root.findAll(anyKind(kinds)).map((node) => {
    const { start, end } = node.range();
    return { node, id: node.id(), kind: node.kind(), startIndex: start.index, endIndex: end.index, line: start.line + 1, outerFrame: null };
  }).sort((left, right) => left.startIndex - right.startIndex || right.endIndex - left.endIndex);
  let innermostFrame = null;
  for (const entry of entries) {
    while (innermostFrame && innermostFrame.endIndex <= entry.startIndex) innermostFrame = innermostFrame.outerFrame;
    entry.outerFrame = innermostFrame;
    if (FRAME_KINDS.has(entry.kind)) innermostFrame = entry;
  }
  return entries;
}

function framesAround(entry) {
  const frames = [];
  for (let frame = entry.outerFrame; frame; frame = frame.outerFrame) frames.push(frame);
  return frames;
}

function scopeIdOf(entry, names) {
  return framesAround(entry).find((frame) => names.functionIds.has(frame.id))?.id ?? names.rootId;
}

function setIn(namesByKey, key, name, functionId) {
  if (!namesByKey.has(key)) namesByKey.set(key, new Map());
  namesByKey.get(key).set(name, functionId);
}

function memberKeyOf(name, isStatic) {
  return isStatic ? `static ${name}` : name;
}

function isStaticMember(memberNode) {
  return memberNode.children().some((child) => child.kind() === "static");
}

function memberOf(functionNode) {
  if (functionNode.kind() === "method_definition") return { nameNode: functionNode.field("name"), ownerId: functionNode.parent()?.id(), isStatic: isStaticMember(functionNode) };
  const holder = functionNode.parent();
  if (!holder || !MEMBER_HOLDER_KINDS.has(holder.kind())) return null;
  return { nameNode: holder.field("name") ?? holder.field("property") ?? holder.field("key"), ownerId: holder.parent()?.id(), isStatic: isStaticMember(holder) };
}

function boundNamesIn(pattern) {
  if (!pattern) return [];
  if (pattern.kind() === "identifier") return [pattern.text()];
  return pattern.findAll(anyKind(BOUND_NAME_KINDS)).map((nameNode) => nameNode.text());
}

function parameterNamesOf(functionNode) {
  return new Set(boundNamesIn(functionNode.field("parameters") ?? functionNode.field("parameter")));
}

function unwrapped(valueNode) {
  let current = valueNode;
  while (current && WRAPPER_KINDS.has(current.kind())) current = current.children().find((child) => child.isNamed());
  return current;
}

function recordLoopVariable(entry, names) {
  if (!entry.node.field("kind")) return;
  for (const name of boundNamesIn(entry.node.field("left"))) setIn(names.lexicalByScope, scopeIdOf(entry, names), name, null);
}

function recordClass({ node }, names) {
  const name = node.field("name")?.text();
  if (name) names.receiverByName.set(name, { ownerId: node.field("body")?.id(), isStatic: true });
}

function recordDeclarator(entry, names) {
  const nameNode = entry.node.field("name");
  const value = unwrapped(entry.node.field("value"));
  const functionId = names.functionIds.has(value?.id()) ? value.id() : null;
  for (const name of boundNamesIn(nameNode)) setIn(names.lexicalByScope, scopeIdOf(entry, names), name, functionId);
  if (value?.kind() === "object") names.receiverByName.set(nameNode.text(), { ownerId: value.id(), isStatic: false });
  if (value?.kind() === "class") names.receiverByName.set(nameNode.text(), { ownerId: value.field("body")?.id(), isStatic: true });
  if (functionId !== null) names.labelById.set(functionId, nameNode.text());
}

function recordFunction(entry, names) {
  const { node, id } = entry;
  names.parameterNamesById.set(id, parameterNamesOf(node));
  if (isDeferredCallback(node)) names.deferredIds.add(id);
  const member = memberOf(node);
  if (member) names.receiverByFrame.set(id, { ownerId: member.ownerId, isStatic: member.isStatic });
  if (member?.nameNode && MEMBER_NAME_KINDS.has(member.nameNode.kind())) {
    setIn(names.memberByOwner, member.ownerId, memberKeyOf(member.nameNode.text(), member.isStatic), id);
    names.labelById.set(id, member.nameNode.text());
    return;
  }
  const ownName = node.field("name");
  if (ownName?.kind() !== "identifier") return;
  if (!names.labelById.has(id)) names.labelById.set(id, ownName.text());
  if (DECLARED_FUNCTION_KINDS.has(entry.kind)) setIn(names.lexicalByScope, scopeIdOf(entry, names), ownName.text(), id);
}

const DECLARATION_RECORDERS = [
  { kinds: FIELD_KINDS, record: ({ node, id }, names) => names.receiverByFrame.set(id, { ownerId: node.parent()?.id(), isStatic: isStaticMember(node) }) },
  { kinds: CLASS_KINDS, record: recordClass },
  { kinds: new Set(["for_in_statement"]), record: recordLoopVariable },
  { kinds: new Set(["variable_declarator"]), record: recordDeclarator },
];

function declaredNamesOf(root, entries, functionEntries) {
  const names = {
    lexicalByScope: new Map(), memberByOwner: new Map(), receiverByFrame: new Map(), receiverByName: new Map(), labelById: new Map(), parameterNamesById: new Map(),
    deferredIds: new Set(), functionIds: new Set(functionEntries.map(({ id }) => id)), rootId: root.id(),
  };
  for (const entry of entries) DECLARATION_RECORDERS.find(({ kinds }) => kinds.has(entry.kind))?.record(entry, names);
  for (const entry of functionEntries) recordFunction(entry, names);
  return names;
}

function lexicalTargetOf(name, frames, names) {
  for (const { id, kind, node } of frames) {
    if (!names.functionIds.has(id)) continue;
    if (names.parameterNamesById.get(id).has(name)) return null;
    const scopedNames = names.lexicalByScope.get(id);
    if (scopedNames?.has(name)) return scopedNames.get(name);
    if (kind !== "method_definition" && node.field("name")?.text() === name) return id;
  }
  return names.lexicalByScope.get(names.rootId)?.get(name) ?? null;
}

function receiverOf(objectNode, frames, names) {
  if (objectNode?.kind() === "this") return names.receiverByFrame.get(frames.find(({ kind }) => THIS_BINDER_KINDS.has(kind))?.id);
  if (objectNode?.kind() !== "identifier") return undefined;
  const isParameter = frames.some(({ id }) => names.parameterNamesById.get(id)?.has(objectNode.text()));
  return isParameter ? undefined : names.receiverByName.get(objectNode.text());
}

function isDeferredCallback(functionNode) {
  const callArguments = functionNode.parent();
  if (callArguments?.kind() !== "arguments") return false;
  const receiver = callArguments.parent()?.field("function");
  return DEFERRING_CALL_NAMES.has((receiver?.field("property") ?? receiver)?.text());
}

function callerIdOf(frames, names) {
  const caller = frames.find(({ id }) => names.labelById.has(id) || names.deferredIds.has(id));
  return names.labelById.has(caller?.id) ? caller.id : null;
}

function targetOf(callee, frames, names) {
  if (callee.kind() === "identifier") return lexicalTargetOf(callee.text(), frames, names);
  if (callee.kind() !== "member_expression") return null;
  const property = callee.field("property");
  const receiver = MEMBER_NAME_KINDS.has(property?.kind()) ? receiverOf(callee.field("object"), frames, names) : undefined;
  return names.memberByOwner.get(receiver?.ownerId)?.get(memberKeyOf(property?.text(), receiver?.isStatic)) ?? null;
}

function calledNodesOf(callNode) {
  const callee = callNode.field("function");
  if (!callee) return [];
  const isIterating = callee.kind() === "member_expression" && ITERATING_CALL_NAMES.has(callee.field("property")?.text());
  const callback = isIterating ? callNode.field("arguments")?.children().find((child) => child.isNamed()) : null;
  return callback ? [callee, callback] : [callee];
}

function resolvedCallsIn(entries, names) {
  return entries.filter(({ kind }) => kind === "call_expression").flatMap((entry) => {
    const frames = framesAround(entry);
    const callerId = callerIdOf(frames, names);
    if (callerId === null) return [];
    const targetIds = calledNodesOf(entry.node).map((calledNode) => targetOf(calledNode, frames, names));
    return targetIds.filter((targetId) => names.labelById.has(targetId)).map((targetId) => ({ callerId, targetId, line: entry.line }));
  });
}

function reachableFrom(startId, targetIdsByCaller) {
  const reached = new Set();
  const pending = [...(targetIdsByCaller.get(startId) ?? [])];
  while (pending.length > 0) {
    const nextId = pending.pop();
    if (reached.has(nextId)) continue;
    reached.add(nextId);
    pending.push(...(targetIdsByCaller.get(nextId) ?? []));
  }
  return reached;
}

function messageOf(callerName, targetName) {
  const cycle = callerName === targetName ? `${callerName} calls itself` : `${callerName} calls ${targetName}, which calls back into ${callerName}`;
  return `${cycle}; use a loop with an explicit stack`;
}

function recursiveCallsIn(root, languageName) {
  const entries = nestedEntriesOf(root, languageName);
  const functionEntries = entries.filter(({ kind }) => FUNCTION_KINDS.includes(kind));
  if (functionEntries.length > MAX_FUNCTIONS_PER_FILE) throw new Error(`more than ${MAX_FUNCTIONS_PER_FILE} functions`);
  const names = declaredNamesOf(root, entries, functionEntries);
  const calls = resolvedCallsIn(entries, names);
  const targetIdsByCaller = new Map([...Map.groupBy(calls, ({ callerId }) => callerId)].map(([callerId, callerCalls]) => [callerId, callerCalls.map(({ targetId }) => targetId)]));
  const reachedByTarget = new Map();
  return calls.filter(({ callerId, targetId }) => {
    if (!reachedByTarget.has(targetId)) reachedByTarget.set(targetId, reachableFrom(targetId, targetIdsByCaller));
    return callerId === targetId || reachedByTarget.get(targetId).has(callerId);
  }).map(({ callerId, targetId, line }) => ({ line, message: messageOf(names.labelById.get(callerId), names.labelById.get(targetId)) }));
}

function scriptTextOf(filePath) {
  const source = fs.readFileSync(filePath, "utf8");
  const scriptPattern = COMPONENT_SCRIPT_PATTERNS[path.extname(filePath).toLowerCase()];
  if (!scriptPattern) return source;
  let scriptText = "";
  for (const { 0: block, index } of source.matchAll(scriptPattern)) {
    const openingLength = block.match(/^(?:---|<script\b[^>]*>)/i)[0].length;
    const closingLength = block.match(/(?:---|<\/script>)$/i)[0].length;
    scriptText += source.slice(scriptText.length, index + openingLength).replace(/[^\n]/g, " ") + block.slice(openingLength, -closingLength);
  }
  return scriptText;
}

function scannedFile(parser, filePath) {
  const languageName = LANGUAGE_NAME_BY_EXTENSION[path.extname(filePath).toLowerCase()];
  if (!languageName) return [];
  try {
    const syntaxRoot = parser.parse(parser.Lang[languageName], scriptTextOf(filePath)).root();
    return recursiveCallsIn(syntaxRoot, languageName).map((call) => ({ ...call, path: filePath }));
  } catch (scanError) {
    return [{ unread: `${filePath}: ${scanError.message}` }];
  }
}

function scannedRows(filePaths) {
  try {
    const parser = loadParser();
    return parser ? filePaths.flatMap((filePath) => scannedFile(parser, filePath)) : [{ unread: "@ast-grep/napi not installed" }];
  } catch (loadError) {
    return [{ unread: `@ast-grep/napi does not load: ${loadError.message}` }];
  }
}

process.stdout.write(JSON.stringify(scannedRows(process.argv.slice(2))));
