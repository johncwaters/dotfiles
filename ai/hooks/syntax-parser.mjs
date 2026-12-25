import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { npmGlobalRoots } from "./validate-file.mjs";

const GRAMMAR_PACKAGE_BY_LANGUAGE = { rust: "@ast-grep/lang-rust", go: "@ast-grep/lang-go" };
const loadInstalled = createRequire(import.meta.url);
const registeredLanguages = new Set();

export function installedPackage(packageName) {
  const packagePath = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, packageName)).find((candidate) => fs.existsSync(candidate));
  return packagePath ? loadInstalled(packagePath) : null;
}

function registerGrammar(parser, languageName) {
  if (registeredLanguages.size > 0) return;
  const grammar = installedPackage(GRAMMAR_PACKAGE_BY_LANGUAGE[languageName]);
  if (!grammar) return;
  parser.registerDynamicLanguage({ [languageName]: grammar });
  registeredLanguages.add(languageName);
}

export function parserFor(languageName) {
  const parser = installedPackage("@ast-grep/napi");
  if (!parser) return null;
  const isAddedGrammar = languageName in GRAMMAR_PACKAGE_BY_LANGUAGE;
  if (isAddedGrammar) registerGrammar(parser, languageName);
  if (isAddedGrammar && !registeredLanguages.has(languageName)) return null;
  const language = isAddedGrammar ? languageName : parser.Lang[languageName];
  return (source) => parser.parse(language, source).root();
}
