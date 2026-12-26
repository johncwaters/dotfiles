import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { npmGlobalRoots } from "./validate-file.mjs";

const loadInstalled = createRequire(import.meta.url);

export function installedPackage(packageName) {
  const packagePath = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, packageName)).find((candidate) => fs.existsSync(candidate));
  return packagePath ? loadInstalled(packagePath) : null;
}

export function parserFor(languageName) {
  const parser = installedPackage("@ast-grep/napi");
  return parser ? (source) => parser.parse(parser.Lang[languageName], source).root() : null;
}
