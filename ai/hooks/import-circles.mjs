import fs from "node:fs";
import path from "node:path";
import { extensionOf } from "./judged-code.mjs";
import { hasGeneratedHeader, isGeneratedPath } from "./size-scanner.mjs";
import { installedPackage, parserFor } from "./syntax-parser.mjs";

const LANGUAGE_NAME_BY_EXTENSION = {
  ".js": "JavaScript", ".jsx": "JavaScript", ".mjs": "JavaScript", ".cjs": "JavaScript",
  ".ts": "TypeScript", ".mts": "TypeScript", ".cts": "TypeScript", ".tsx": "Tsx",
};
const RESOLVER_PACKAGE = "oxc-resolver";
const RESOLVER_OPTIONS = {
  tsconfig: "auto",
  extensions: [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json"],
  extensionAlias: { ".js": [".ts", ".tsx", ".js"], ".jsx": [".tsx", ".jsx"], ".mjs": [".mts", ".mjs"], ".cjs": [".cts", ".cjs"] },
  conditionNames: ["import", "module", "default"],
  mainFields: ["module", "main"],
};
const TYPE_STATEMENT_RE = /^(?:import|export)\s+type\b(?!\s*(?:,|from\b))/;
const UNREADABLE_CONFIG_RE = /^Failed to load tsconfig/;
const BINDING_KINDS = { rule: { any: [{ kind: "import_specifier" }, { kind: "namespace_import" }] } };
const TYPE_POSITIONS = [{ kind: "type_query" }, { kind: "nested_type_identifier" }, { kind: "export_statement", regex: String.raw`^export\s+type\b` }];

function valueNamesIn(root, languageName) {
  const skippedPositions = [{ kind: "import_statement" }, ...(languageName === "JavaScript" ? [] : TYPE_POSITIONS)];
  const nameNodes = root.findAll({
    rule: {
      any: [{ kind: "identifier" }, { kind: "shorthand_property_identifier" }],
      not: { inside: { any: skippedPositions, stopBy: "end" } },
    },
  });
  return new Set(nameNodes.map((nameNode) => nameNode.text()));
}

function rememberedByKey(compute) {
  const answerByKey = new Map();
  return (key) => {
    if (!answerByKey.has(key)) answerByKey.set(key, compute(key));
    return answerByKey.get(key);
  };
}

function isTypeSpecifier(specifier) {
  return specifier.children()[0].kind() === "type" && specifier.children().length > 1;
}

function isErasedImport(importStatement, valueNames) {
  const clause = importStatement.children().find((child) => child.kind() === "import_clause");
  if (!clause) return false;
  const defaultNames = clause.children().filter((child) => child.kind() === "identifier");
  const listedNames = clause.findAll(BINDING_KINDS).filter((binding) => !isTypeSpecifier(binding)).map((binding) => binding.children().findLast((child) => child.kind() === "identifier"));
  return ![...defaultNames, ...listedNames].some((nameNode) => valueNames.has(nameNode?.text()));
}

function isTypeExport(exportStatement) {
  const specifiers = exportStatement.findAll({ rule: { kind: "export_specifier" } });
  return specifiers.length > 0 && specifiers.every(isTypeSpecifier);
}

function runtimeImportsIn(root, languageName) {
  const statements = root.children().filter((statement) => statement.field("source") && !TYPE_STATEMENT_RE.test(statement.text()));
  if (statements.length === 0) return [];
  const valueNames = valueNamesIn(root, languageName);
  return statements.filter((statement) => (statement.kind() === "import_statement" ? !isErasedImport(statement, valueNames) : !isTypeExport(statement)));
}

function importLinesOf(filePath, resolver) {
  const languageName = LANGUAGE_NAME_BY_EXTENSION[extensionOf(filePath)];
  if (!languageName || isGeneratedPath(filePath)) return new Map();
  const source = fs.readFileSync(filePath, "utf8");
  if (hasGeneratedHeader(source)) return new Map();
  const importedFiles = runtimeImportsIn(parserFor(languageName)(source), languageName).map((statement) => {
    const { path: importedPath, error: resolveError } = resolver.resolveFileSync(path.resolve(filePath), statement.field("source").text().slice(1, -1));
    if (UNREADABLE_CONFIG_RE.test(resolveError)) throw new Error(resolveError);
    return [importedPath ? path.relative("", importedPath) : "..", statement.range().start.line + 1];
  });
  return new Map(importedFiles.filter(([importedFile]) => importedFile !== filePath && !importedFile.startsWith("..") && !importedFile.includes("node_modules")).reverse());
}

function circlesThrough(filePath, importsOf) {
  const isImporter = (candidate) => importsOf(candidate).has(filePath);
  return Array.from(importsOf(filePath), ([second, line]) => {
    const thirds = [...importsOf(second).keys()].filter((third) => third !== filePath && isImporter(third));
    const otherMembers = [...(isImporter(second) ? [[second]] : []), ...thirds.map((third) => [second, third])];
    return otherMembers.map((others) => ({ path: filePath, line, names: [filePath, ...others].sort((name, otherName) => name.localeCompare(otherName)) }));
  }).flat();
}

function rowOf({ names, ...place }) {
  return {
    ...place, rule: "house(no-import-circle)",
    message: `${names.join(" and ")} import each other in a circle; move what they share into a file that imports none of them`,
  };
}

function importCirclesIn(filePaths) {
  const { ResolverFactory } = installedPackage(RESOLVER_PACKAGE) ?? {};
  if (!ResolverFactory || !parserFor("TypeScript")) return [{ unread: "the import resolver or the parser is not installed" }];
  const resolver = new ResolverFactory(RESOLVER_OPTIONS);
  const unreadRows = [];
  const importsOf = rememberedByKey((filePath) => {
    try {
      return importLinesOf(filePath, resolver);
    } catch (readError) {
      unreadRows.push({ unread: `${filePath}: ${readError.message}` });
      return new Map();
    }
  });
  const circles = filePaths.flatMap((filePath) => circlesThrough(path.normalize(filePath), importsOf));
  const circleByNames = new Map(circles.reverse().map((circle) => [circle.names.join("\0"), circle]));
  return [...unreadRows, ...Array.from(circleByNames.values(), rowOf)];
}

process.stdout.write(JSON.stringify(importCirclesIn(process.argv.slice(2))));
