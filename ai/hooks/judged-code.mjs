import path from "node:path";
import { withoutJsxProse } from "./jsx-prose.mjs";
import { hasGeneratedHeader } from "./size-scanner.mjs";

const MARKUP_EXTENSIONS = new Set([".vue", ".svelte", ".astro", ".html", ".htm"]);
const TEMPLATED_EXTENSIONS = new Set([".html", ".htm"]);
const JSX_EXTENSIONS = new Set([".jsx", ".tsx", ".js"]);
const SHELL_STARTUP_RE = /^\.?(?:bash|zsh)(?:rc|env|_profile|_login|_logout|_aliases)$|^\.?z(?:profile|login|logout)$|^\.profile$/;
const EXTENSION_BY_INTERPRETER = [
  [/^(?:ba|z|k|da)?sh$/, ".sh"],
  [/^(?:(?:python|pypy)[\d.]*|uv)$/, ".py"],
  [/^(?:node|nodejs|bun)$/, ".js"],
  [/^(?:deno|tsx|ts-node)$/, ".ts"],
  [/^ruby$/, ".rb"],
];
const FRONT_MATTER_RE = /^---\r?\n[\s\S]*?\r?\n(?=---)/;
const SCRIPT_OPENING_RE = /<script\b(?<attributes>[^>]{0,500})>/gi;
const SCRIPT_CLOSING = String.raw`</script(?:[\s/][^>]{0,100})?>`;
const JSX_SCRIPT_RE = /<script\b[^>]{0,500}(?<![\w-])(?:type|lang)\s*=\s*["']?(?:text\/)?(?:babel|jsx|tsx)\b/i;
const TEMPLATE_TAG_RE = /\{%[^\n]{0,300}?%\}|\{#[^\n]{0,300}?#\}|\{\{[^\n{}]{0,300}\}\}/g;
const SCRIPT_TYPE_RE = /(?<![\w-])type\s*=\s*["']?(?<type>[^\s"'>]+)/i;
const CODE_TYPE_RE = /^(?:module|(?:text|application)\/(?:x-)?(?:java|ecma|type)script|text\/(?:babel|jsx|tsx|ts))$/i;

export function extensionOf(filePath) {
  return path.extname(String(filePath)).toLowerCase();
}

function shebangExtension(content) {
  const words = /^#![ \t]*([^\n]*)/.exec(content)?.[1].trim().split(/\s+/) ?? [];
  const extensions = words.map((word) => EXTENSION_BY_INTERPRETER.find(([interpreter]) => interpreter.test(path.basename(word)))?.[1]);
  return extensions.find((extension) => extension !== undefined) ?? "";
}

export function judgedPathOf(filePath, content) {
  const extension = extensionOf(filePath);
  if (extension === "") return `${filePath}${SHELL_STARTUP_RE.test(path.basename(filePath)) ? ".sh" : shebangExtension(String(content))}`;
  if (MARKUP_EXTENSIONS.has(extension)) return `${filePath}${JSX_SCRIPT_RE.test(String(content)) ? ".tsx" : ".ts"}`;
  return extension === ".pyi" ? `${filePath}.py` : filePath;
}

function isCodeScript(attributes) {
  const type = SCRIPT_TYPE_RE.exec(attributes)?.groups.type;
  return type === undefined || CODE_TYPE_RE.test(type);
}

function scriptElementRangesIn(source, firstIndex) {
  const ranges = [];
  const closingRe = new RegExp(SCRIPT_CLOSING, "gi");
  for (const { 0: opening, index, groups } of source.matchAll(SCRIPT_OPENING_RE)) {
    if (index < (ranges.at(-1)?.end ?? firstIndex) || !isCodeScript(groups.attributes)) continue;
    closingRe.lastIndex = index + opening.length;
    const end = closingRe.exec(source)?.index;
    if (end === undefined) return ranges;
    ranges.push({ start: index + opening.length, end });
  }
  return ranges;
}

function scriptRangesIn(source, extension) {
  const frontMatter = extension === ".astro" ? source.match(FRONT_MATTER_RE)?.[0] : undefined;
  const frontMatterRanges = frontMatter ? [{ start: "---".length, end: frontMatter.length }] : [];
  return [...frontMatterRanges, ...scriptElementRangesIn(source, frontMatter?.length ?? 0)];
}

function blanked(text) {
  return text.replace(/[^\n]/g, " ");
}

function scriptBlocksIn(source, extension) {
  let scriptText = "";
  for (const { start, end } of scriptRangesIn(source, extension)) {
    scriptText += blanked(source.slice(scriptText.length, start)) + source.slice(start, end);
  }
  return scriptText;
}

function withoutTemplateTags(scriptText) {
  return scriptText.replace(TEMPLATE_TAG_RE, (tag) => (tag.startsWith("{{") ? "_".padEnd(tag.length) : " ".repeat(tag.length)));
}

function markupCodeIn(source, extension) {
  if (hasGeneratedHeader(source)) return "";
  const scriptText = scriptBlocksIn(source, extension);
  const code = TEMPLATED_EXTENSIONS.has(extension) ? withoutTemplateTags(scriptText) : scriptText;
  return JSX_SCRIPT_RE.test(source) ? withoutJsxProse(code) : code;
}

export function judgedCodeOf(filePath, content) {
  const source = String(content);
  const extension = extensionOf(filePath);
  if (MARKUP_EXTENSIONS.has(extension)) return markupCodeIn(source, extension);
  return JSX_EXTENSIONS.has(extension) ? withoutJsxProse(source) : source;
}
