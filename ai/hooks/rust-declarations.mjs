import path from "node:path";
import { enclosingOf, isTraitImplementation, nodesOfKinds, ownerOf } from "./rust-syntax.mjs";

const OWNER_KINDS = ["impl_item", "trait_item"];
const TYPE_KINDS = ["struct_item", "enum_item", "union_item"];
const CRATE_ROOT_FILES = new Set(["lib.rs", "main.rs"]);

export function withoutGenerics(typeText) {
  return typeText.replace(/(?:::)?<[^]*>$/, "").trim();
}

function lastSegmentOf(pathText) {
  return withoutGenerics(pathText).split("::").at(-1);
}

function moduleScopeOf(node) {
  return (enclosingOf(node, ["mod_item"]) ?? node.ancestors().at(-1)).id();
}

function listedByKey(entries) {
  return new Map([...Map.groupBy(entries, ({ key }) => key)]);
}

function crateModulesOf(filePath) {
  const segments = filePath.split(path.sep);
  const sourceIndex = segments.lastIndexOf("src");
  const inSource = segments.slice(sourceIndex + 1);
  if (sourceIndex === -1 || inSource[0] === "bin" || (inSource.length === 1 && CRATE_ROOT_FILES.has(inSource[0]))) return [];
  return [...inSource.slice(0, -1), path.basename(filePath, ".rs")].filter((segment) => segment !== "mod");
}

function ownerNameOf(owner) {
  return owner.kind() === "trait_item" ? `trait ${owner.field("name").text()}` : withoutGenerics(owner.field("type").text());
}

function traitTextOf(owner) {
  return owner.kind() === "trait_item" ? owner.field("name").text() : owner.field("trait")?.text();
}

export function declarationsIn(root, functionNodes, filePath) {
  const localTypeNames = new Set(nodesOfKinds(root, TYPE_KINDS).map((typeNode) => typeNode.field("name").text()));
  const modules = nodesOfKinds(root, ["mod_item"]).map((moduleNode) => ({ key: `${moduleScopeOf(moduleNode)} ${moduleNode.field("name").text()}`, id: moduleNode.id(), parentId: moduleScopeOf(moduleNode) }));
  const externalNodes = nodesOfKinds(root, ["function_signature_item"]).filter((signatureNode) => signatureNode.parent().parent()?.kind() === "foreign_mod_item");
  const functions = [...functionNodes, ...externalNodes].map((functionNode) => {
    const owner = ownerOf(functionNode);
    const [id, name] = [functionNode.id(), functionNode.field("name").text()];
    if (!owner) return { id, name, key: `${enclosingOf(functionNode, ["block"])?.id() ?? moduleScopeOf(functionNode)} ${name}` };
    const traitText = isTraitImplementation(owner) ? traitTextOf(owner) : undefined;
    return { id, name, key: `${moduleScopeOf(owner)} ${ownerNameOf(owner)} ${name}`, traitText, typeText: owner.field("type")?.text(), mayHideOwnMethod: traitText !== undefined && !localTypeNames.has(ownerNameOf(owner)) };
  });
  return {
    rootId: root.id(),
    crateModules: crateModulesOf(filePath),
    modulesByKey: listedByKey(modules),
    parentByModuleId: new Map(modules.map(({ id, parentId }) => [id, parentId])),
    functionsByKey: listedByKey(functions),
    labelById: new Map(functions.map(({ id, name }) => [id, name])),
  };
}

function candidatesOfTrait(candidates, traitText) {
  const exact = candidates.filter((candidate) => candidate.traitText === traitText);
  if (exact.length > 0 || traitText === undefined) return exact.length > 0 ? exact : candidates;
  return candidates.filter((candidate) => candidate.traitText !== undefined && lastSegmentOf(candidate.traitText) === lastSegmentOf(traitText));
}

function targetIdsAmong(candidates, callerId, traitText) {
  const ofTrait = candidatesOfTrait(candidates, traitText);
  const isAmbiguous = new Set(ofTrait.map((candidate) => `${candidate.traitText} for ${candidate.typeText}`)).size > 1;
  if (isAmbiguous || (traitText === undefined && ofTrait.some(({ mayHideOwnMethod }) => mayHideOwnMethod))) return [];
  const ids = ofTrait.map(({ id }) => id);
  return ids.includes(callerId) ? [callerId] : ids;
}

export function freeTargetsOf(name, node, { declarations, callerId }) {
  for (const ancestor of node.ancestors()) {
    const candidates = declarations.functionsByKey.get(`${ancestor.id()} ${name}`);
    if (candidates || ancestor.kind() === "mod_item") return targetIdsAmong(candidates ?? [], callerId);
  }
  return [];
}

export function ownTargetsOf(functionName, node, { declarations, callerId }, traitText) {
  const owner = enclosingOf(node, OWNER_KINDS);
  if (!owner) return [];
  const isOtherTrait = traitText !== undefined && owner.kind() === "trait_item" && lastSegmentOf(traitText) !== owner.field("name").text();
  if (isOtherTrait) return [];
  const candidates = declarations.functionsByKey.get(`${moduleScopeOf(owner)} ${ownerNameOf(owner)} ${functionName}`) ?? [];
  const ofSameType = candidates.filter(({ typeText }) => typeText === owner.field("type")?.text());
  return targetIdsAmong(ofSameType.length > 0 ? ofSameType : candidates, callerId, owner.kind() === "trait_item" ? undefined : traitText);
}

function isOwnTrait(name, node) {
  const owner = enclosingOf(node, OWNER_KINDS);
  return Boolean(owner) && lastSegmentOf(traitTextOf(owner) ?? "") === name;
}

function startingPlaceOf(segments, node, { rootId, crateModules, parentByModuleId }) {
  if (segments[0] === "crate") {
    const isInThisFile = crateModules.every((moduleName, index) => segments[index + 1] === moduleName);
    return { scopeIds: isInThisFile ? [rootId] : [], segmentsLeft: segments.slice(crateModules.length + 1) };
  }
  const firstNamed = segments.findIndex((segment) => segment !== "self" && segment !== "super");
  const segmentsLeft = firstNamed === -1 ? [] : segments.slice(firstNamed);
  const superCount = segments.slice(0, segments.length - segmentsLeft.length).filter((segment) => segment === "super").length;
  const scopeId = Array.from({ length: superCount }).reduce((moduleId) => parentByModuleId.get(moduleId), moduleScopeOf(node));
  return { scopeIds: scopeId === undefined ? [] : [scopeId], segmentsLeft };
}

export function pathTargetsOf({ segments, functionName, isCalledOnSelf }, node, context) {
  const { declarations, callerId } = context;
  if (segments.join() === "Self") return ownTargetsOf(functionName, node, context);
  if (isCalledOnSelf && isOwnTrait(segments.at(-1), node)) return ownTargetsOf(functionName, node, context, segments.join("::"));
  const { scopeIds: startIds, segmentsLeft } = startingPlaceOf(segments, node, declarations);
  let scopeIds = startIds;
  for (const [index, segment] of segmentsLeft.entries()) {
    const moduleIds = scopeIds.flatMap((scopeId) => declarations.modulesByKey.get(`${scopeId} ${segment}`) ?? []).map(({ id }) => id);
    if (moduleIds.length === 0) {
      const isType = index === segmentsLeft.length - 1;
      return isType ? targetIdsAmong(scopeIds.flatMap((scopeId) => declarations.functionsByKey.get(`${scopeId} ${segment} ${functionName}`) ?? []), callerId) : [];
    }
    scopeIds = moduleIds;
  }
  return targetIdsAmong(scopeIds.flatMap((scopeId) => declarations.functionsByKey.get(`${scopeId} ${functionName}`) ?? []), callerId);
}
