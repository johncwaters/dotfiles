import path from "node:path";
import { pathInRepositoryOf } from "./repo-ownership.mjs";

export const MAX_FILE_LINES = 500;
const CODE_EXTENSIONS = new Set([
  ".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts",
  ".java", ".c", ".h", ".cc", ".cpp", ".hpp", ".cs", ".go", ".rs",
  ".swift", ".kt", ".kts", ".scala", ".dart", ".php", ".groovy",
  ".py", ".gd", ".sh", ".bash", ".zsh", ".rb", ".lua", ".pl", ".pm",
  ".astro", ".vue", ".svelte",
]);
const TEST_PATH_PATTERN = /(?:^|\/)(?:tests?|__tests__|spec|e2e)\/|[._-](?:test|spec)\.[^/]+$|(?:^|\/)(?:test_[^/]*|conftest)\.py$/;
const GENERATED_PATH_PATTERN = /(?:^|\/)(?:_?generated|__generated__|vendor|dist)\/|\.(?:gen|generated|min|pb)\.[^/]+$|\.(?:g|freezed|mocks|gr)\.dart$|\.d\.[cm]?ts$|_pb2(?:_grpc)?\.py$/;
const MIGRATION_PATH_PATTERN = /(?:^|\/)migrations\//;
const GENERATED_HEADER_PATTERN = /^\s*(?:\/\/|\/?\*|#|--|<!--).*(?:@generated\b|\bDO NOT EDIT\b|\bauto-?generated\b(?: (?:by|from|file|code|using|via|with)\b|[.!:;,)]|\s*(?:\*\/|-->)?\s*$))/im;
const HEADER_LINES = 5;

export function isTestPath(filePath) {
  return TEST_PATH_PATTERN.test(filePath);
}

function hasSizeExemptName(filePath) {
  return isTestPath(filePath) || GENERATED_PATH_PATTERN.test(filePath) || MIGRATION_PATH_PATTERN.test(filePath);
}

export function isGeneratedPath(filePath) {
  return GENERATED_PATH_PATTERN.test(filePath) && GENERATED_PATH_PATTERN.test(pathInRepositoryOf(filePath));
}

export function isSizeExemptPath(filePath) {
  return hasSizeExemptName(filePath) && hasSizeExemptName(pathInRepositoryOf(filePath));
}

export function hasGeneratedHeader(content) {
  return GENERATED_HEADER_PATTERN.test(content.split("\n", HEADER_LINES).join("\n"));
}

export function lineCountOf(content) {
  return content.replace(/\n$/, "").split("\n").length;
}

export function fileSizeSyntaxFor(filePath) {
  const extension = path.extname(filePath).toLowerCase();
  const isCode = extension === "" || CODE_EXTENSIONS.has(extension);
  return isCode && !isSizeExemptPath(filePath) ? { needsShebang: extension === "" } : null;
}

export function scanExcessFileLines(content, { needsShebang }) {
  if (needsShebang && !content.startsWith("#!")) return [];
  const lineCount = lineCountOf(content);
  if (lineCount <= MAX_FILE_LINES || hasGeneratedHeader(content)) return [];
  return Array(lineCount - MAX_FILE_LINES).fill(`the file has ${lineCount} lines, the limit is ${MAX_FILE_LINES}`);
}
