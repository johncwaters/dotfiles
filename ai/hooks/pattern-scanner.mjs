import { isScriptPath, languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { extensionOf } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { parsedRootOf } from "./syntax-scanner.mjs";

const PYTHON_IMPORT_RE = /^[ \t]*from[ \t]+\S+[ \t]+import[ \t]*(?:\([^)]{0,4000}\)|[^\n]*)/gm;
const LOOSE_JSDOC_RE = /@(?:type|param|returns?|typedef|property|prop|template|this|satisfies)\s*\{[^{}\n]*(?<!['"\w])any(?!['"\w])[^\n]*/g;
const DOUBLE_CAST_RE = /\bas\s+unknown\s+as\b/g;
const LOOSE_PYTHON_RE = /(?:[:[|,(]|->)[ \t]*(?:typing\.|t\.)?Any\b/g;
const LOOSE_DART_RE = /(?:\b(?:final|late|static|required|covariant|external|abstract)[ \t]+|(?<![<\w$.][ \t]{0,8}))\bdynamic\??[ \t]+(?!Function\b)[a-z_$][\w$]*(?=\s*[=;,)(}])/g;
const ENDLESS_SCRIPT_RE = /\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*(?:true|1|!\s*(?:false|0))\s*\)/g;
const ENDLESS_PYTHON_RE = /\bwhile[ \t]+\(?(?:True|1|not[ \t]+(?:False|0))\)?[ \t]*:|\bin[ \t]+itertools\.count\(/g;
const ENDLESS_BARE_WORD_RE = /\bwhile\s+\(?\s*true\s*\)?\s*[{:]/g;
const ENDLESS_GO_RE = /\bfor\s+(?:true\s*|;\s*;\s*)?\{(?!\s*select\b)/g;
const ENDLESS_SHELL_RE = /(?<![\w-])(?:while[ \t]+(?:true|:|\(\([ \t]*1[ \t]*\)\))|until[ \t]+false|for[ \t]*\(\([^;\n]{0,200};[ \t]*;)/g;
const RISKY_RUST_RE = /\bunsafe(?:\s*\{|\s+(?:fn|impl|trait|extern)\b)|\bmacro_rules!|\bmpsc::channel(?:::<[^()]{0,200}>)?\(\s*\)|(?<!\bfn\s+)\bunbounded_channel(?:::<[^()]{0,200}>)?\(|(?:\b(?:mpsc|\w*channel|flume|kanal)::|(?<!::|\.|\bfn\s+)\b)unbounded(?:::<[^()]{0,200}>)?\(|\bmem::forget\(|\bManuallyDrop::new\(|\b(?:Box|Vec|String)::leak\(|\.leak\(\s*\)/g;

const EFFECT_HOOK_RE = /\b(?:React\.)?use(?:Isomorphic)?(?:Layout|Insertion)?Effect\s*(?:\(|\bas\b)/g;

const SCRIPT_EXTENSIONS = [".js", ".mjs", ".cjs", ".jsx"];
const TYPESCRIPT_EXTENSIONS = [".ts", ".tsx", ".mts", ".cts"];
const SHELL_EXTENSIONS = [".sh", ".bash", ".zsh"];

function patternsFor(extensions, pattern) {
  return extensions.map((extension) => [extension, pattern]);
}

const LOOSE_TEXT = new Map([[".py", LOOSE_PYTHON_RE], [".dart", LOOSE_DART_RE]]);
const ENDLESS_LOOPS = new Map([
  ...patternsFor([...SCRIPT_EXTENSIONS, ...TYPESCRIPT_EXTENSIONS, ".dart", ".java", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".kt", ".kts", ".php", ".scala"], ENDLESS_SCRIPT_RE),
  ...patternsFor([".rs", ".swift", ".gd"], ENDLESS_BARE_WORD_RE),
  [".go", ENDLESS_GO_RE],
  ...patternsFor(SHELL_EXTENSIONS, ENDLESS_SHELL_RE),
  [".py", ENDLESS_PYTHON_RE],
]);
const EFFECT_HOOKS = new Map(patternsFor([...SCRIPT_EXTENSIONS, ...TYPESCRIPT_EXTENSIONS], EFFECT_HOOK_RE));
const RISKY_RUST = new Map([[".rs", RISKY_RUST_RE]]);

function syntaxIn(patternByExtension, filePath) {
  const pattern = patternByExtension.get(extensionOf(filePath));
  return pattern && !isGeneratedPath(filePath) ? { pattern, language: languageOf(filePath) } : null;
}

export function looseTypeSyntaxFor(filePath) {
  const language = languageOf(filePath);
  if (!isScriptPath(filePath)) return syntaxIn(LOOSE_TEXT, filePath);
  return isGeneratedPath(filePath) ? null : { filePath, language };
}

export const endlessLoopSyntaxFor = (filePath) => syntaxIn(ENDLESS_LOOPS, filePath);
export const effectHookSyntaxFor = (filePath) => syntaxIn(EFFECT_HOOKS, filePath);
export const riskyRustSyntaxFor = (filePath) => syntaxIn(RISKY_RUST, filePath);

export function scanPatternLines(content, { pattern, language }) {
  const source = String(content);
  if (source.search(pattern) < 0 || hasGeneratedHeader(source)) return [];
  const code = maskNonCode(source, language).replace(PYTHON_IMPORT_RE, (statement) => statement.replace(/[^\n]/g, " "));
  return Array.from(code.matchAll(pattern), ({ index, 0: found }) => shownLineAt(source, index + found.length - 1));
}

function looseTypeOffsetsIn(source, { filePath, language }) {
  const documented = Array.from(source.matchAll(LOOSE_JSDOC_RE), ({ index }) => index);
  if (!TYPESCRIPT_EXTENSIONS.includes(extensionOf(filePath))) return documented;
  const casts = source.search(DOUBLE_CAST_RE) < 0 ? [] : Array.from(maskNonCode(source, language).matchAll(DOUBLE_CAST_RE), ({ index }) => index);
  const root = /\bany\b/.test(source) ? parsedRootOf(source, filePath) : null;
  const anyTypes = root?.findAll({ rule: { kind: "predefined_type", regex: "^any$" } }) ?? [];
  return [...documented, ...casts, ...anyTypes.map((node) => node.range().start.index)];
}

export function scanLooseTypeLines(content, syntax) {
  if (syntax.pattern) return scanPatternLines(content, syntax);
  const source = String(content);
  if (hasGeneratedHeader(source)) return [];
  return looseTypeOffsetsIn(source, syntax).map((offset) => shownLineAt(source, offset));
}
