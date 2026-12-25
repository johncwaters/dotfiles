import { codeLinesOf, enclosingBracketIndexBefore, languageOf, maskNonCode, shownLineAt } from "./code-lexer.mjs";
import { extensionOf } from "./judged-code.mjs";
import { scanRustElseLines } from "./rust-else.mjs";

const STATEMENT_EXTENSIONS = new Set([
  ".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts",
  ".java", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".go", ".rs",
  ".swift", ".kt", ".kts", ".scala", ".dart", ".php", ".groovy",
  ".py", ".gd", ".sh", ".bash", ".zsh", ".rb", ".lua", ".pl", ".pm",
]);
const COLON_BLOCK_EXTENSIONS = new Set([".py", ".gd"]);
const LONGEST_LOOK_BACK = 1000;
const ELSE_WORD = "else";
const BRANCH_KEYWORD_RE = new RegExp(String.raw`(?<![\w$.]|#[ \t]{0,8})(?:${ELSE_WORD}|elif|elsif)\b`, "g");
const COLON_BRANCH_RE = new RegExp(String.raw`^\s*(?:${ELSE_WORD}\s*:|elif\b)`);
const COLON_ELSE_RE = new RegExp(String.raw`^${ELSE_WORD}\s*:`);
const COLON_OPENER_RE = /^(?:async\s+)?(if|elif|for|while|try|except)\b/;
const RUBY_OPENER_RE = /^(begin|rescue|if|unless|case|while|until|for|def|class|module)\b/;
const RUBY_ELSE_RE = new RegExp(String.raw`^${ELSE_WORD}\b`);
const OPEN_GUARD_RE = new RegExp(String.raw`\bguard\b(?:(?!\b${ELSE_WORD}\b)[^])*$`);
const LONGEST_BRANCH = 4000;
const VALUE_POSITION_RE = /(?:[=(,+*/%&|<:-]|->|\breturn(?:@\w+)?|\w\s+(?:or|and|xor|to))$/;
const LAMBDA_OPENING_RE = /(?:^|\n)(?![^\n]*\b(?:fun|def|if|for|while|when|do|try|catch|init|class|object)\b[^\n]*$)[^\n]*[\w)>]\s*\{$/;
const LOOP_ELSE_OPENERS = new Set(["for", "while", "try", "except"]);

function codeBefore(code, index) {
  return code.slice(Math.max(0, index - LONGEST_LOOK_BACK), index);
}

function isIfWordAt(code, position) {
  return code.startsWith("if", position) && !/[\w$.]/.test(code[position - 1] ?? " ") && !/[\w$]/.test(code[position + 2] ?? " ");
}

function owningIfIndexBefore(code, index) {
  let depth = 0;
  for (let position = index - 1; position >= Math.max(0, index - LONGEST_BRANCH); position--) {
    if (")]}".includes(code[position])) depth++;
    if ("([{".includes(code[position])) depth--;
    if (depth < 0) return -1;
    if (depth === 0 && isIfWordAt(code, position)) return position;
  }
  return -1;
}

function isValueBranch(code, index) {
  const following = code.slice(index + ELSE_WORD.length, index + LONGEST_LOOK_BACK);
  if (/^\s*->/.test(following)) return true;
  const ifIndex = owningIfIndexBefore(code, index);
  if (ifIndex < 0 || /^\s*if\b/.test(following)) return false;
  const leading = codeBefore(code, ifIndex).trimEnd();
  return VALUE_POSITION_RE.test(leading) || LAMBDA_OPENING_RE.test(leading);
}

function isDartCollectionBranch(code, index) {
  if (code[enclosingBracketIndexBefore(code, index, LONGEST_LOOK_BACK)] === "[" || /^\s*\.\.\./.test(code.slice(index + ELSE_WORD.length))) return true;
  return !/[};]$/.test(codeBefore(code, index).trimEnd());
}

const EXEMPTION_BY_EXTENSION = {
  ".swift": (code, index) => OPEN_GUARD_RE.test(codeBefore(code, index)),
  ".kt": isValueBranch,
  ".kts": isValueBranch,
  ".scala": isValueBranch,
  ".dart": isDartCollectionBranch,
};

function forgetDeeperOpeners(openersByIndent, indentation) {
  for (const depth of openersByIndent.keys()) {
    if (depth > indentation) openersByIndent.delete(depth);
  }
}

function isColonLoopElse(trimmed, openersByIndent, indentation) {
  const isExempt = COLON_ELSE_RE.test(trimmed) && LOOP_ELSE_OPENERS.has(openersByIndent.get(indentation));
  const opening = COLON_OPENER_RE.exec(trimmed);
  if (COLON_ELSE_RE.test(trimmed)) openersByIndent.delete(indentation);
  if (opening) openersByIndent.set(indentation, opening[1]);
  return isExempt;
}

function isRubyRescueElse(trimmed, openersByIndent, indentation) {
  const isExempt = RUBY_ELSE_RE.test(trimmed) && openersByIndent.get(indentation) === "rescue";
  const opening = RUBY_OPENER_RE.exec(trimmed);
  if (/^end\b/.test(trimmed)) openersByIndent.delete(indentation);
  if (opening) openersByIndent.set(indentation, opening[1]);
  return isExempt;
}

function indentedElseLines(source, { extension, language }) {
  const isRuby = extension === ".rb";
  const isExemptLine = isRuby ? isRubyRescueElse : isColonLoopElse;
  const openersByIndent = new Map();
  return codeLinesOf(source, language).flatMap(({ line, code }) => {
    const indentation = /^\s*/.exec(code)[0].replaceAll("\t", "        ").length;
    forgetDeeperOpeners(openersByIndent, indentation);
    if (isExemptLine(code.trim(), openersByIndent, indentation)) return [];
    const branches = isRuby ? code.match(BRANCH_KEYWORD_RE) : code.match(COLON_BRANCH_RE);
    return Array.from(branches ?? [], () => line.trim());
  });
}

export function elseSyntaxFor(filePath) {
  const extension = extensionOf(filePath);
  return STATEMENT_EXTENSIONS.has(extension) ? { extension, language: languageOf(filePath) } : null;
}

export function scanElseLines(content, syntax) {
  const source = String(content);
  if (source.search(BRANCH_KEYWORD_RE) < 0) return [];
  if (syntax.extension === ".rs") return scanRustElseLines(source);
  if (COLON_BLOCK_EXTENSIONS.has(syntax.extension) || syntax.extension === ".rb") return indentedElseLines(source, syntax);
  const code = maskNonCode(source, syntax.language);
  const isExempt = EXEMPTION_BY_EXTENSION[syntax.extension] ?? (() => false);
  return Array.from(code.matchAll(BRANCH_KEYWORD_RE)).filter(({ index }) => !isExempt(code, index)).map(({ index }) => shownLineAt(source, index));
}
