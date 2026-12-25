import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { npmGlobalRoots } from "./validate-file.mjs";

const FEWEST_WRAPPED_STATEMENTS = 3;
const MOST_PARSED_KEPT = 2;
const DECLARATION_KINDS = new Set(["lexical_declaration", "variable_declaration"]);
const NESTING_KINDS = ["ternary_expression", "function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition", "for_statement", "for_in_statement", "while_statement"];
const LANGUAGE_NAME_BY_EXTENSION = {
  ".js": "JavaScript", ".jsx": "JavaScript", ".mjs": "JavaScript", ".cjs": "JavaScript",
  ".ts": "TypeScript", ".mts": "TypeScript", ".cts": "TypeScript", ".tsx": "Tsx",
  ".vue": "TypeScript", ".svelte": "TypeScript", ".astro": "TypeScript",
};
const COMPONENT_EXTENSIONS = new Set([".vue", ".svelte", ".astro"]);
const FRONT_MATTER_RE = /^---\r?\n[\s\S]*?\r?\n(?=---)/;
const SCRIPT_OPENING_RE = /<script\b[^>]{0,500}>/gi;

export function extensionOf(filePath) {
  return path.extname(String(filePath)).toLowerCase();
}

export function languageNameOf(filePath) {
  return LANGUAGE_NAME_BY_EXTENSION[extensionOf(filePath)];
}

function scriptRangesIn(source, extension) {
  const frontMatter = extension === ".astro" ? source.match(FRONT_MATTER_RE)?.[0] : undefined;
  const ranges = frontMatter ? [{ start: "---".length, end: frontMatter.length }] : [];
  const closing = /<\/script>/gi;
  for (const { 0: opening, index } of source.matchAll(SCRIPT_OPENING_RE)) {
    if (index < (ranges.at(-1)?.end ?? 0)) continue;
    closing.lastIndex = index + opening.length;
    const end = closing.exec(source)?.index;
    if (end === undefined) return ranges;
    ranges.push({ start: index + opening.length, end });
  }
  return ranges;
}

export function scriptTextIn(source, extension) {
  if (!COMPONENT_EXTENSIONS.has(extension)) return source;
  let scriptText = "";
  for (const { start, end } of scriptRangesIn(source, extension)) {
    scriptText += source.slice(scriptText.length, start).replace(/[^\n]/g, " ") + source.slice(start, end);
  }
  return scriptText;
}

export function loadParser() {
  const packagePath = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, "@ast-grep", "napi")).find((candidate) => fs.existsSync(candidate));
  return packagePath ? createRequire(import.meta.url)(packagePath) : null;
}

const parsedRootByText = new Map();

function parse(languageName, source) {
  try {
    const parser = loadParser();
    return parser ? parser.parse(parser.Lang[languageName], source).root() : null;
  } catch {
    return null;
  }
}

export function parsedRootOf(content, filePath) {
  const languageName = languageNameOf(filePath);
  if (!languageName) return null;
  const source = scriptTextIn(String(content), extensionOf(filePath));
  const key = `${languageName}\n${source}`;
  if (!parsedRootByText.has(key)) {
    if (parsedRootByText.size >= MOST_PARSED_KEPT) parsedRootByText.delete(parsedRootByText.keys().next().value);
    parsedRootByText.set(key, parse(languageName, source));
  }
  return parsedRootByText.get(key);
}

function statementsIn(block) {
  return block.children().filter((child) => child.isNamed() && child.kind() !== "comment");
}

function withoutParentheses(node) {
  let inner = node;
  while (inner?.kind() === "parenthesized_expression") inner = statementsIn(inner)[0];
  return inner;
}

function ternariesInBranchesOf(ternary) {
  return ["consequence", "alternative"].map((branch) => withoutParentheses(ternary.field(branch))).filter((branch) => branch?.kind() === "ternary_expression");
}

function wrappingBranchesOf(bodyOwner) {
  const block = bodyOwner.field("body");
  if (block?.kind() !== "statement_block") return [];
  const statements = statementsIn(block);
  const last = statements.at(-1);
  if (last?.kind() !== "if_statement" || last.field("alternative")) return [];
  const wrapped = last.field("consequence");
  if (wrapped.kind() !== "statement_block" || statementsIn(wrapped).length < FEWEST_WRAPPED_STATEMENTS) return [];
  return statements.slice(0, -1).every((statement) => DECLARATION_KINDS.has(statement.kind())) ? [last] : [];
}

export function nestingSyntaxFor(filePath) {
  return languageNameOf(filePath) && !isGeneratedPath(filePath) ? { filePath } : null;
}

export function scanNestingLines(content, { filePath }) {
  const source = String(content);
  const root = hasGeneratedHeader(source) ? null : parsedRootOf(source, filePath);
  if (!root) return [];
  const sourceLines = source.split("\n");
  return root.findAll({ rule: { any: NESTING_KINDS.map((kind) => ({ kind })) } })
    .flatMap((node) => (node.kind() === "ternary_expression" ? ternariesInBranchesOf(node) : wrappingBranchesOf(node)))
    .map((node) => sourceLines[node.range().start.line].trim());
}
