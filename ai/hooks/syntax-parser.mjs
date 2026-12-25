import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { npmGlobalRoots } from "./validate-file.mjs";

const RUST = "rust";
const loadInstalled = createRequire(import.meta.url);
const registeredLanguages = new Set();

function installedPackage(packageName) {
  const packagePath = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, packageName)).find((candidate) => fs.existsSync(candidate));
  return packagePath ? loadInstalled(packagePath) : null;
}

function registerRust(parser) {
  if (registeredLanguages.has(RUST)) return true;
  const grammar = installedPackage("@ast-grep/lang-rust");
  if (!grammar) return false;
  parser.registerDynamicLanguage({ [RUST]: grammar });
  registeredLanguages.add(RUST);
  return true;
}

export function parserFor(languageName) {
  const parser = installedPackage("@ast-grep/napi");
  if (!parser || (languageName === RUST && !registerRust(parser))) return null;
  const language = languageName === RUST ? RUST : parser.Lang[languageName];
  return (source) => parser.parse(language, source).root();
}
