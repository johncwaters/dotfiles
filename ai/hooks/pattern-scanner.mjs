import { languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { extensionOf } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";

const ENDLESS_SCRIPT_RE = /\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*(?:true|1|!\s*(?:false|0))\s*\)/g;
const ENDLESS_PYTHON_RE = /\bwhile[ \t]+\(?(?:True|1|not[ \t]+(?:False|0))\)?[ \t]*:|\bin[ \t]+itertools\.count\(/g;
const ENDLESS_BARE_WORD_RE = /\bwhile\s+\(?\s*true\s*\)?\s*[{:]/g;
const ENDLESS_GO_RE = /\bfor\s+(?:true\s*|;\s*;\s*)?\{(?!\s*select\b)/g;
const ENDLESS_SHELL_RE = /(?<![\w-])(?:while[ \t]+(?:true|:|\(\([ \t]*1[ \t]*\)\))|until[ \t]+false|for[ \t]*\(\([^;\n]{0,200};[ \t]*;)/g;

const SCRIPT_EXTENSIONS = [".js", ".mjs", ".cjs", ".jsx"];
const TYPESCRIPT_EXTENSIONS = [".ts", ".tsx", ".mts", ".cts"];
const SHELL_EXTENSIONS = [".sh", ".bash", ".zsh"];

function patternsFor(extensions, pattern) {
  return extensions.map((extension) => [extension, pattern]);
}

const ENDLESS_LOOPS = new Map([
  ...patternsFor([...SCRIPT_EXTENSIONS, ...TYPESCRIPT_EXTENSIONS, ".dart", ".java", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".kt", ".kts", ".php", ".scala"], ENDLESS_SCRIPT_RE),
  ...patternsFor([".rs", ".swift", ".gd"], ENDLESS_BARE_WORD_RE),
  [".go", ENDLESS_GO_RE],
  ...patternsFor(SHELL_EXTENSIONS, ENDLESS_SHELL_RE),
  [".py", ENDLESS_PYTHON_RE],
]);

export function endlessLoopSyntaxFor(filePath) {
  const pattern = ENDLESS_LOOPS.get(extensionOf(filePath));
  return pattern && !isGeneratedPath(filePath) ? { pattern, language: languageOf(filePath) } : null;
}

export function scanPatternLines(content, { pattern, language }) {
  const source = String(content);
  if (source.search(pattern) < 0 || hasGeneratedHeader(source)) return [];
  return Array.from(maskNonCode(source, language).matchAll(pattern), ({ index, 0: found }) => shownLineAt(source, index + found.length - 1));
}
