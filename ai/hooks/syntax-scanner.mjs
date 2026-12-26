import { extensionOf } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { parserFor } from "./syntax-parser.mjs";

const MOST_PARSED_KEPT = 2;
const LANGUAGE_NAME_BY_EXTENSION = {
  ".js": "JavaScript", ".jsx": "JavaScript", ".mjs": "JavaScript", ".cjs": "JavaScript",
  ".ts": "TypeScript", ".mts": "TypeScript", ".cts": "TypeScript", ".tsx": "Tsx",
  ".rs": "rust",
};

export function languageNameOf(filePath) {
  return LANGUAGE_NAME_BY_EXTENSION[extensionOf(filePath)];
}

const parsedRootByText = new Map();

function parse(languageName, source) {
  try {
    return parserFor(languageName)?.(source) ?? null;
  } catch {
    return null;
  }
}

export function parsedRootOf(content, filePath) {
  const languageName = languageNameOf(filePath);
  if (!languageName) return null;
  const source = String(content);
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

function scriptNestingNodesIn(root) {
  return root.findAll({ rule: { kind: "ternary_expression" } }).flatMap(ternariesInBranchesOf);
}

export function nestingSyntaxFor(filePath) {
  const languageName = languageNameOf(filePath);
  return languageName && languageName !== "rust" && !isGeneratedPath(filePath) ? { filePath } : null;
}

export function scanNestingLines(content, { filePath }) {
  const source = String(content);
  const root = hasGeneratedHeader(source) ? null : parsedRootOf(source, filePath);
  if (!root) return [];
  const sourceLines = source.split("\n");
  return scriptNestingNodesIn(root).map((node) => sourceLines[node.range().start.line].trim());
}
