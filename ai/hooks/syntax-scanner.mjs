import { extensionOf } from "./judged-code.mjs";
import { rustNestingNodesIn } from "./rust-syntax.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { parserFor } from "./syntax-parser.mjs";

const FEWEST_WRAPPED_STATEMENTS = 3;
const MOST_PARSED_KEPT = 2;
const DECLARATION_KINDS = new Set(["lexical_declaration", "variable_declaration"]);
const NESTING_KINDS = ["ternary_expression", "function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition", "for_statement", "for_in_statement", "while_statement"];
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

function scriptNestingNodesIn(root) {
  return root.findAll({ rule: { any: NESTING_KINDS.map((kind) => ({ kind })) } })
    .flatMap((node) => (node.kind() === "ternary_expression" ? ternariesInBranchesOf(node) : wrappingBranchesOf(node)));
}

export function nestingSyntaxFor(filePath) {
  return languageNameOf(filePath) && !isGeneratedPath(filePath) ? { filePath } : null;
}

export function scanNestingLines(content, { filePath }) {
  const source = String(content);
  const root = hasGeneratedHeader(source) ? null : parsedRootOf(source, filePath);
  if (!root) return [];
  const sourceLines = source.split("\n");
  const nestingNodes = languageNameOf(filePath) === "rust" ? rustNestingNodesIn(root) : scriptNestingNodesIn(root);
  return nestingNodes.map((node) => sourceLines[node.range().start.line].trim());
}
