import path from "node:path";

const EXTENSION_BY_INTERPRETER = [
  [/^(?:ba|z|k|da)?sh$/, ".sh"],
  [/^(?:(?:python|pypy)[\d.]*|uv)$/, ".py"],
  [/^(?:node|nodejs|bun)$/, ".js"],
  [/^(?:deno|tsx|ts-node)$/, ".ts"],
  [/^ruby$/, ".rb"],
];

export function extensionOf(filePath) {
  return path.extname(String(filePath)).toLowerCase();
}

export function shebangExtensionOf(content) {
  const words = /^#![ \t]*([^\n]*)/.exec(content)?.[1].trim().split(/\s+/) ?? [];
  const extensions = words.map((word) => EXTENSION_BY_INTERPRETER.find(([interpreter]) => interpreter.test(path.basename(word)))?.[1]);
  return extensions.find((extension) => extension !== undefined) ?? "";
}
