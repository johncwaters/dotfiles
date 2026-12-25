import { languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { extensionOf, parsedRootOf, scriptTextIn } from "./syntax-scanner.mjs";

const PYTHON_IMPORT_RE = /^[ \t]*from[ \t]+\S+[ \t]+import[ \t]*(?:\([^)]{0,4000}\)|[^\n]*)/gm;
const LOOSE_PYTHON_RE = /(?:[:[|,(]|->)[ \t]*(?:typing\.|t\.)?Any\b/g;
const ENDLESS_SCRIPT_RE = /\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*true\s*\)/g;
const ENDLESS_PYTHON_RE = /\bwhile[ \t]+\(?(?:True|1)\)?[ \t]*:/g;
const ENDLESS_SHELL_RE = /(?<![\w-])(?:while[ \t]+(?:true|:|\(\([ \t]*1[ \t]*\)\))|until[ \t]+false|for[ \t]*\(\([^;\n]{0,200};[ \t]*;)/g;
const RISKY_RUST_RE = /\bunsafe(?:\s*\{|\s+(?:fn|impl|trait|extern)\b)|\bmacro_rules!|\bmpsc::channel(?:::<[^()]{0,200}>)?\(\s*\)|(?<!\bfn\s+)\bunbounded_channel(?:::<[^()]{0,200}>)?\(|(?:\b(?:mpsc|\w*channel|flume|kanal)::|(?<!::|\.|\bfn\s+)\b)unbounded(?:::<[^()]{0,200}>)?\(|\bmem::forget\(|\bBox::leak\(/g;

const SCRIPT_EXTENSIONS = [".js", ".mjs", ".cjs", ".jsx"];
const TYPESCRIPT_EXTENSIONS = [".ts", ".tsx", ".mts", ".cts"];
const COMPONENT_EXTENSIONS = [".vue", ".svelte", ".astro"];
const SHELL_EXTENSIONS = [".sh", ".bash", ".zsh"];

function patternsFor(extensions, pattern) {
  return extensions.map((extension) => [extension, pattern]);
}

const TYPED_SCRIPT_EXTENSIONS = new Set([...TYPESCRIPT_EXTENSIONS, ...COMPONENT_EXTENSIONS]);
const LOOSE_PYTHON = new Map(patternsFor([".py", ".pyi"], LOOSE_PYTHON_RE));
const ENDLESS_LOOPS = new Map([
  ...patternsFor([...SCRIPT_EXTENSIONS, ...TYPESCRIPT_EXTENSIONS, ...COMPONENT_EXTENSIONS, ".dart"], ENDLESS_SCRIPT_RE),
  ...patternsFor(SHELL_EXTENSIONS, ENDLESS_SHELL_RE),
  [".py", ENDLESS_PYTHON_RE],
]);
const RISKY_RUST = new Map([[".rs", RISKY_RUST_RE]]);

function syntaxIn(patternByExtension, filePath) {
  const extension = extensionOf(filePath);
  const pattern = patternByExtension.get(extension);
  if (!pattern || isGeneratedPath(filePath)) return null;
  const languagePath = COMPONENT_EXTENSIONS.includes(extension) ? "script.ts" : filePath;
  return { pattern, extension, language: languageOf(languagePath) ?? languageOf(languagePath, "//") };
}

export function looseTypeSyntaxFor(filePath) {
  if (!TYPED_SCRIPT_EXTENSIONS.has(extensionOf(filePath))) return syntaxIn(LOOSE_PYTHON, filePath);
  return isGeneratedPath(filePath) ? null : { filePath };
}

export const endlessLoopSyntaxFor = (filePath) => syntaxIn(ENDLESS_LOOPS, filePath);
export const riskyRustSyntaxFor = (filePath) => syntaxIn(RISKY_RUST, filePath);

export function scanPatternLines(content, { pattern, language, extension }) {
  const source = String(content);
  if (source.search(pattern) < 0 || hasGeneratedHeader(source)) return [];
  const code = maskNonCode(scriptTextIn(source, extension), language).replace(PYTHON_IMPORT_RE, (statement) => statement.replace(/[^\n]/g, " "));
  return Array.from(code.matchAll(pattern), ({ index, 0: found }) => shownLineAt(source, index + found.length - 1));
}

export function scanLooseTypeLines(content, syntax) {
  if (syntax.pattern) return scanPatternLines(content, syntax);
  const source = String(content);
  const root = !/\bany\b/.test(source) || hasGeneratedHeader(source) ? null : parsedRootOf(source, syntax.filePath);
  if (!root) return [];
  const sourceLines = source.split("\n");
  return root.findAll({ rule: { kind: "predefined_type", regex: "^any$" } }).map((node) => sourceLines[node.range().start.line].trim());
}
