import path from "node:path";
import { isScriptPath, languageOf, nonCodeSpansOf } from "./code-lexer.mjs";
import { configCommentLanguageOf, DOCKERFILE_NAME_RE, MAKEFILE_NAME_RE, withoutEmbeddedText } from "./config-comments.mjs";
import { extensionOf, isMarkupPath, markupOutsideScriptsOf, styleBlocksIn } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";

const JSDOC_TAG_RE =
  /^[ \t]*(?:\/\*\*[ \t]*)?(?:\*[ \t]*)?@(param|returns?|type|typedef|template|property|prop|callback|this|typeParam|satisfies|import|deprecated|override|internal|public|private|protected|readonly)\b/m;
const TOOL_PRAGMA_RE =
  /^(?<opener>\/\/|\/\*\*?|\*)[ \t]*@(?<name>[\w-]+)[ \t]+(?<value>[^\s*]+)[ \t]*(?:\*\/)?$/;
const MAX_TOOL_PRAGMA_VALUE_LENGTH = 64;
const PRAGMA_WORDS = "[a-z0-9][a-z0-9_]*(?:[.-][a-z0-9_]+){0,2}";
const ENVIRONMENT_VALUE_RE =
  /^(?:[a-z][a-z0-9]*(?:-[a-z0-9]+){0,2}|(?:\.{1,2}\/)+\w+(?:[.-]\w+){0,3}(?:\/\w+(?:[.-]\w+){0,3})*)$/;
const JSX_FACTORY_VALUE_RE = /^[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)?$/;
const PACKAGE_SPECIFIER_RE = new RegExp(`^(?:@${PRAGMA_WORDS}\\/)?${PRAGMA_WORDS}(?:\\/${PRAGMA_WORDS})?$`);
const TOOL_PRAGMA_VALUE_RE_BY_NAME = new Map([
  ["vitest-environment", ENVIRONMENT_VALUE_RE],
  ["jest-environment", ENVIRONMENT_VALUE_RE],
  ["jsx", JSX_FACTORY_VALUE_RE],
  ["jsxFrag", JSX_FACTORY_VALUE_RE],
  ["jsxImportSource", PACKAGE_SPECIFIER_RE],
  ["jsxRuntime", /^(?:classic|automatic)$/],
]);
const ANY_EXTENSION = null;
const WEBPACK_NAMES = "(?:ChunkName|FetchPriority|Mode|Prefetch|Preload|Include|Exclude|Exports|Ignore)";
const WEBPACK_VALUE = String.raw`(?:"[^"*]*"|'[^'*]*'|true|false|-?\d+|\/[^\s*]+\/|\[[^\]*]*\])`;
const TOOL_DIRECTIVES = [
  [ANY_EXTENSION, /^\/\/\/[ \t]*<(?:reference|amd-module)(?:[ \t]+(?:path|types|lib|name|resolution-mode|no-default-lib|preserve)="[^"\s]*")+[ \t]*\/>$/],
  [ANY_EXTENSION, /^\/\/ ?@ts-check$/],
  [ANY_EXTENSION, /^\/\*[ \t]*(?:[@#]__(?:PURE|NO_SIDE_EFFECTS)__|@vite-ignore)[ \t]*\*\/$/],
  [ANY_EXTENSION, new RegExp(String.raw`^\/\*[ \t]*webpack${WEBPACK_NAMES}:[ \t]*${WEBPACK_VALUE}(?:,[ \t]*webpack${WEBPACK_NAMES}:[ \t]*${WEBPACK_VALUE})*[ \t]*\*\/$`)],
  [".go", /^\/\/go:(?:build|debug|embed|generate|linkname|wasmexport|wasmimport)[ \t]\S.*$/],
  [".go", /^\/\/go:(?:fix inline|noescape|noinline|norace|nosplit|notinheap|uintptrescapes)$/],
  [".go", /^\/\/export \w+$/],
  [".go", /^\/\/ ?\+(?:build|genclient|groupName|k8s|kubebuilder)(?:[ :=]\S*)*$/],
  [".swift", /^\/\/ ?swift-tools-version:[ \t]?[\d.]+$/],
  [".rb", /^#[ \t]*(?:frozen_string_literal: (?:true|false)|typed: \w+)$/],
  [ANY_EXTENSION, /^#[ \t]*-\*- coding: [\w-]+ -\*-$/],
  [ANY_EXTENSION, /^#[ \t]*(?:shellcheck (?:source|shell|source-path)=\S+|yaml-language-server: \$schema=\S+)$/],
  [ANY_EXTENSION, /^#cloud-config$/],
  [/^\.gcloudignore$/, /^#!include:\S+$/],
  [ANY_EXTENSION, /^#[ \t]*(?:renovate: \w+=\S.*|:schema \S+)$/],
  [DOCKERFILE_NAME_RE, /^#[ \t]*(?:syntax|escape|check)[ \t]*=[ \t]*\S+$/i],
  [MAKEFILE_NAME_RE, /^##@[ \t]*\S.*$/],
  [ANY_EXTENSION, /^(?:\/\/|#)[ \t]*x-release-please-[\w-]+$/],
  [ANY_EXTENSION, /^(?:\/\/|#)[ \t]*(?:todo)?(?:ruleid|ok): [\w.-]+$/],
  [".sql", /^--> statement-breakpoint$/],
  [".sql", /^--[ \t]*\+goose (?:Up|Down|StatementBegin|StatementEnd|NO TRANSACTION|ENVSUB (?:ON|OFF))$/],
  [".sql", /^--[ \t]*migrate:(?:up|down)(?: transaction:(?:true|false))?$/],
  [".sql", /^--[ \t]*name: \w+ :(?:one|many|exec|execrows|execresult|execlastid|copyfrom|batchexec|batchone|batchmany)$/],
];
const TOOL_SECTIONS = [
  { path: /\.py$/, start: /^# \/\/\/ script$/, end: /^# \/\/\/$/, line: /^#(?: *$| +(?:[\w."-]+ *=.*|\[[^#]*\],?|[\]"'}][^#]*)$)/ },
  { path: /_test\.go$/, start: /^\/\/ (?:Unordered output|Output):/i, end: null, line: /^\/\// },
];
const LICENCE_NOTICE_RE = /^\W*(?:SPDX-[\w-]+:|(?:copyright\b|\(c\)|©).*(?:\d{4}|\(c\)|©|all rights reserved))/i;
const LICENCE_PARAGRAPH_RE = /^\W*(?:licensed (?:to|under)\b|permission (?:is hereby granted|to use)\b|redistributions?\b|unless required by applicable law\b|you (?:may not use this|may obtain a copy|should have received a copy)\b|use of this source code is governed by\b|the above copyright notice\b|neither the name\b|(?:the|this) software is provided\b|the author disclaims\b|in no event\b|see the (?:copyright|licen[sc]e)\b|this (?:file|library|program|software|source code|code|package|module|project|crate)(?: \w+){0,3} (?:is|are) (?:licensed|free software|part of|subject to|distributed|provided|made available|released|dual)\b|(?:dual[- ])?licen[sc]ed\b)/i;
const LICENCE_WORDING_RE = /copyright|licen[sc]e|all rights reserved|warrant(?:y|ies)|merchantab|liab(?:le|ility)/i;
const BEFORE_FIRST_COMMENT_RE = /^(?:#![^\n]*\n)?(?:<\?php)?\s*$/;

export function commentSyntaxFor(filePath) {
  const language = configCommentLanguageOf(filePath) ?? languageOf(filePath);
  if (!language || isGeneratedPath(filePath)) return null;
  const extension = path.extname(filePath).toLowerCase();
  return {
    language,
    allowsToolPragmas: isScriptPath(filePath),
    isGo: extension === ".go",
    directives: TOOL_DIRECTIVES.filter(([readIn]) => readIn === ANY_EXTENSION || readIn === extension || (readIn instanceof RegExp && readIn.test(path.basename(filePath)))).map(([, pattern]) => pattern),
    sections: TOOL_SECTIONS.filter((section) => section.path.test(filePath)),
  };
}

function isToolPragma(trimmed, insideDocBlock) {
  const pragma = TOOL_PRAGMA_RE.exec(trimmed);
  if (!pragma) return false;
  if (pragma.groups.opener === "*" && !insideDocBlock) return false;
  const valueGrammar = TOOL_PRAGMA_VALUE_RE_BY_NAME.get(pragma.groups.name);
  if (!valueGrammar) return false;
  return pragma.groups.value.length <= MAX_TOOL_PRAGMA_VALUE_LENGTH && valueGrammar.test(pragma.groups.value);
}

function isReadByTool({ ownText, isDocBlock }, syntax) {
  if (syntax.allowsToolPragmas && isToolPragma(ownText, isDocBlock)) return true;
  if (syntax.directives.some((pattern) => pattern.test(ownText))) return true;
  return isDocBlock && (ownText === "/**" || ownText === "*/" || JSDOC_TAG_RE.test(ownText));
}

function trimmedLines(text) {
  return text.split("\n").map((line) => line.trim());
}

function commentLinesOf(text, { start, end }) {
  const lineStart = text.lastIndexOf("\n", start - 1) + 1;
  const isWholeLine = text.slice(lineStart, start).trim() === "";
  const lineEnd = text.indexOf("\n", end);
  const shownEnd = isWholeLine || text.slice(start, end).includes("\n") ? lineEnd : end;
  const shownTexts = trimmedLines(text.slice(start, shownEnd === -1 ? text.length : shownEnd));
  const isDocBlock = text.startsWith("/**", start);
  return trimmedLines(text.slice(start, end)).map((ownText, index) => ({ ownText, shownText: shownTexts[index], isDocBlock }));
}

function adjacentCommentRuns(text, comments) {
  const runs = [];
  comments.forEach((comment, index) => {
    const isAdjacent = index > 0 && /^[ \t]*\n?[ \t]*$/.test(text.slice(comments[index - 1].end, comment.start));
    if (!isAdjacent) runs.push({ start: comment.start, lines: [] });
    const run = runs.at(-1);
    run.end = comment.end;
    run.lines.push(...commentLinesOf(text, comment));
  });
  return runs;
}

function linesOutsideLicence(text, run) {
  const isLicence = run.lines.some(({ ownText }) => LICENCE_NOTICE_RE.test(ownText) || LICENCE_PARAGRAPH_RE.test(ownText));
  if (!isLicence || !BEFORE_FIRST_COMMENT_RE.test(text.slice(0, run.start))) return run.lines;
  let isInParagraph = false;
  return run.lines.filter(({ ownText }) => {
    const isBlank = !/\w/.test(ownText);
    isInParagraph = !isBlank && (isInParagraph || LICENCE_PARAGRAPH_RE.test(ownText));
    return !isBlank && !isInParagraph && !LICENCE_NOTICE_RE.test(ownText) && !LICENCE_WORDING_RE.test(ownText);
  });
}

function linesOutsideSection(lines, { start, end, line: sectionLine }) {
  let isInside = false;
  return lines.filter(({ ownText }) => {
    if (start.test(ownText)) {
      isInside = true;
      return false;
    }
    if (!isInside) return true;
    if (end?.test(ownText)) {
      isInside = false;
      return false;
    }
    return !sectionLine.test(ownText);
  });
}

function countedLinesOf(text, run, syntax) {
  if (syntax.isGo && /^\s*import "C"/.test(text.slice(run.end, run.end + 80))) return [];
  const lines = syntax.sections.reduce(linesOutsideSection, linesOutsideLicence(text, run));
  return lines.filter((line) => !isReadByTool(line, syntax)).map(({ shownText }) => shownText);
}

function commentRunsIn(text, syntax) {
  return adjacentCommentRuns(text, [...nonCodeSpansOf(text, syntax.language)].filter(({ isComment }) => isComment));
}

export function everyCommentLine(content, syntax) {
  return commentRunsIn(withoutEmbeddedText(String(content), syntax.language), syntax).flatMap(({ lines }) => lines.map(({ shownText }) => shownText));
}

export function scanCommentLines(content, syntax) {
  const text = withoutEmbeddedText(String(content), syntax.language);
  if (hasGeneratedHeader(text)) return [];
  return commentRunsIn(text, syntax).flatMap((run) => countedLinesOf(text, run, syntax));
}

const MARKUP_COMMENT_RE = /<!--(?!-?>|\s*-->|\[if\b|\[endif\]|\s*<!\[endif\]|[\w:-]+-->|\s*x-release-please-[\w-]+\s*-->|\s*(?:todo)?(?:ruleid|ok): [\w.-]+\s*-->|\s*#(?:include|echo|set|if|endif)\b)[^]*?(?:-->|$(?![^]))/g;
const TEMPLATE_COMMENT_RE = /\{\s*\/\*[^]*?(?:\*\/|$(?![^]))/g;
const STYLE_PATH_BY_LANGUAGE = { scss: "style.scss", sass: "style.scss", less: "style.less" };

export function markupCommentSyntaxFor(filePath) {
  return isMarkupPath(filePath) && !isGeneratedPath(filePath) ? { extension: extensionOf(filePath) } : null;
}

export function scanMarkupCommentLines(content, { extension }) {
  const source = String(content);
  if (hasGeneratedHeader(source)) return [];
  const markup = markupOutsideScriptsOf(source, extension);
  const templateComments = extension === ".astro" ? [...markup.matchAll(TEMPLATE_COMMENT_RE)] : [];
  const markupLines = [...markup.matchAll(MARKUP_COMMENT_RE), ...templateComments].map(([comment]) => trimmedLines(comment))
    .filter((lines) => !lines.some((line) => LICENCE_NOTICE_RE.test(line)))
    .flatMap((lines) => lines.filter((line) => line !== ""));
  const styleLines = styleBlocksIn(markup).flatMap(({ language, text }) => scanCommentLines(text, commentSyntaxFor(STYLE_PATH_BY_LANGUAGE[language] ?? "style.css")));
  return [...markupLines, ...styleLines];
}
