import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { lintFindings, ruleSetIn } from "../../../hooks/lint-engines.mjs";
import { npmGlobalRoots } from "../../../hooks/validate-file.mjs";
import { readRetroLedger } from "../../running-retros/lib/ledger.ts";
import { textsUnder } from "./case-text.ts";
import { contentHash, EXPORTED_PATHS, filesUnder, git, hashFiles, markdownBytes, SKILLS_PATH, touchedSkills } from "./skill-tree.ts";

export const RULES_TARGET = "coding-rules";
const AGENT_RULES_PATH = "ai/AGENTS.md";
const OXLINT_CONFIG_PATH = "agent-lint/tools/oxlint.json";
const RUFF_RULES_PATH = "agent-lint/tools/ruff-rules.json";
const STANDARD_OXLINT_PATH = path.join(import.meta.dirname, "..", "standard", "oxlint.json");
export const RULES_SURFACE = [AGENT_RULES_PATH, OXLINT_CONFIG_PATH, RUFF_RULES_PATH];
const FORMER_PATH_BY_FILE: Record<string, string> = { [OXLINT_CONFIG_PATH]: "ai/lint/oxlint.json", [RUFF_RULES_PATH]: "ai/lint/ruff-rules.json" };
export const RULES_SURFACE_IN_HISTORY = [...RULES_SURFACE, ...Object.values(FORMER_PATH_BY_FILE)];

const CODE_SECTION = /^<(code_[a-z_]+)>\n([\s\S]*?)^<\/\1>$/gm;
const TAG_LINE = /^\s*<\/?[a-z_]+>/m;
const MISSING_PART = "missing";
const SEVERITIES = ["off", "warn", "error"];
const LINT_TIMEOUT_MS = 60_000;
const LINT_SAMPLES = { "sample.ts": "export const one = 1;\n", "sample.py": "ONE = 1\n" };
const RUFF_CODE = /^[A-Z]+\d*$/;
const RUFF_DEFAULT_LIMITS: Record<string, number> = {
  "lint.mccabe.max-complexity": 10, "lint.pylint.max-args": 5, "lint.pylint.max-bool-expr": 5, "lint.pylint.max-branches": 12, "lint.pylint.max-locals": 15,
  "lint.pylint.max-nested-blocks": 5, "lint.pylint.max-positional-args": 5, "lint.pylint.max-public-methods": 20, "lint.pylint.max-returns": 6, "lint.pylint.max-statements": 50,
};

type OxlintConfig = { plugins?: string[]; rules?: Record<string, unknown> } & Record<string, unknown>;
type RuffRules = { limitRules: string[]; generalRules: string[]; limits: Record<string, number>; settings?: Record<string, unknown> };
type FileTexts = Map<string, string>;

const codeSections = (agentsText: string): string[] => Array.from(agentsText.matchAll(CODE_SECTION), ([section]) => section);
const textOutsideCodeSections = (agentsText: string): string => agentsText.replace(CODE_SECTION, "<$1>");

const sha256 = (text: string): string => createHash("sha256").update(text).digest("hex");

function rulesParts(texts: FileTexts): string[] {
  return RULES_SURFACE.map((file) => {
    const text = texts.get(file);
    if (text === undefined) return MISSING_PART;
    return sha256(file === AGENT_RULES_PATH ? codeSections(text).join("\n") : text);
  });
}

function changedParts(before: string[], after: string[]): string {
  if (before.join() === after.join()) return "";
  return after.map((part, index) => (part === before[index] ? "" : part)).join();
}

function rulesHash(texts: FileTexts): string | null {
  const parts = rulesParts(texts);
  return parts.includes(MISSING_PART) ? null : sha256(parts.join());
}

const rulesBytes = (texts: FileTexts): number => Buffer.byteLength(codeSections(texts.get(AGENT_RULES_PATH) ?? "").join("\n"));

const pathsOverTime = (file: string): string[] => [file, FORMER_PATH_BY_FILE[file] ?? []].flat();

function surfaceTexts(tree: string): FileTexts {
  return new Map(RULES_SURFACE.flatMap((file) => {
    const presentPath = pathsOverTime(file).find((candidate) => fs.existsSync(path.join(tree, candidate)));
    return presentPath === undefined ? [] : [[file, fs.readFileSync(path.join(tree, presentPath), "utf8")] as [string, string]];
  }));
}

function surfaceTextsAt(revisions: string[]): Map<string, FileTexts> {
  const names = revisions.flatMap((revision) => RULES_SURFACE.flatMap((file) => pathsOverTime(file).map((pathThen) => ({ revision, file, pathThen }))));
  const input = names.map(({ revision, pathThen }) => `${revision}:${pathThen}\n`).join("");
  const blobs = execFileSync("git", ["cat-file", "--batch"], { cwd: git(["rev-parse", "--show-toplevel"]), input, maxBuffer: 256 * 1024 * 1024 });
  const textsByRevision = new Map(revisions.map((revision): [string, FileTexts] => [revision, new Map()]));
  let offset = 0;
  for (const { revision, file } of names) {
    const headerEnd = blobs.indexOf("\n", offset);
    const size = blobs.toString("utf8", offset, headerEnd).match(/ blob (\d+)$/)?.[1];
    offset = headerEnd + 1;
    if (size === undefined) continue;
    const texts = textsByRevision.get(revision);
    if (!texts?.has(file)) texts?.set(file, blobs.toString("utf8", offset, offset + Number(size)));
    offset += Number(size) + 1;
  }
  return textsByRevision;
}

export function rulesPartsAt(revisions: string[]): Map<string, string[]> {
  if (revisions.length === 0) return new Map();
  return new Map(Array.from(surfaceTextsAt([...new Set(revisions)]), ([revision, texts]) => [revision, rulesParts(texts)]));
}

export function rulesChangesAt(commits: string[]): Map<string, string> {
  const partsByRevision = rulesPartsAt(commits.flatMap((commit) => [commit, `${commit}^`]));
  return new Map(commits.map((commit) => [commit, changedParts(partsByRevision.get(`${commit}^`) ?? [], partsByRevision.get(commit) ?? [])]));
}

export const rulesChangeBetween = (baseTree: string, tree: string): string => changedParts(rulesParts(surfaceTexts(baseTree)), rulesParts(surfaceTexts(tree)));

export function treeKeys(target: string, treeId: string): string[] {
  if (target !== RULES_TARGET) return [`${target} ${treeId}`];
  return treeId.split(",").flatMap((part, index) => (part === "" || part === MISSING_PART ? [] : [`${target} ${RULES_SURFACE[index]} ${part}`]));
}

export function rulesAt(revision: string): { treeId: string; bytes: number } | null {
  const texts = surfaceTextsAt([revision]).get(revision) ?? new Map();
  const treeId = rulesHash(texts);
  return treeId === null ? null : { treeId, bytes: rulesBytes(texts) };
}

export function targetHash(tree: string, targets: string[]): string {
  if (!targets.includes(RULES_TARGET)) return contentHash(path.join(tree, SKILLS_PATH), targets);
  const hash = rulesHash(surfaceTexts(tree));
  if (hash === null) throw new Error(`${tree} lacks one of ${RULES_SURFACE.join(", ")}`);
  return hash;
}

export function recordedFailureCounts(targets: string[]): Map<string, number> {
  const { proposals } = readRetroLedger();
  const isAbout = (proposalTarget: string, target: string): boolean => (target === RULES_TARGET ? RULES_SURFACE_IN_HISTORY.some((file) => proposalTarget.includes(file)) : `${proposalTarget}/`.includes(`skills/${target}/`));
  return new Map(targets.map((target) => [target, proposals.filter((proposal) => isAbout(proposal.target, target)).length]));
}

export function touchedTargets(target: string, baseTree: string, candidateTree: string): string[] {
  if (target !== RULES_TARGET) return touchedSkills(path.join(baseTree, SKILLS_PATH), path.join(candidateTree, SKILLS_PATH));
  const [base, candidate] = [surfaceTexts(baseTree), surfaceTexts(candidateTree)];
  const changedProblems = [...changesOutsideRules(baseTree, candidateTree, base, candidate), ...loosenedRules(base, candidate)];
  const problems = changedProblems.length > 0 ? changedProblems : rulesThatDoNotRun(candidateTree);
  if (problems.length > 0) throw new Error(`a ${RULES_TARGET} change may only tighten or reword the code rules:\n${problems.join("\n")}`);
  return targetHash(baseTree, [target]) === targetHash(candidateTree, [target]) ? [] : [target];
}

function changesOutsideRules(baseTree: string, candidateTree: string, base: FileTexts, candidate: FileTexts): string[] {
  const hashesByFile = (tree: string): Map<string, string> => {
    const files = EXPORTED_PATHS.flatMap((exportedPath) => filesUnder(path.join(tree, exportedPath)));
    return new Map(files.map((file) => [path.relative(tree, file), hashFiles(tree, [file])]));
  };
  const [baseHashes, candidateHashes] = [hashesByFile(baseTree), hashesByFile(candidateTree)];
  const changedFiles = [...new Set([...baseHashes.keys(), ...candidateHashes.keys()])].filter((file) => !RULES_SURFACE.includes(file) && baseHashes.get(file) !== candidateHashes.get(file));
  return [...changedFiles.map((file) => `${file} is off limits`), ...changedSectionLayout(base.get(AGENT_RULES_PATH) ?? "", candidate.get(AGENT_RULES_PATH) ?? "")];
}

function changedSectionLayout(baseText: string, candidateText: string): string[] {
  const sectionNames = (text: string): string => Array.from(text.matchAll(CODE_SECTION), ([, name]) => name).join();
  const isLayoutChanged = textOutsideCodeSections(baseText) !== textOutsideCodeSections(candidateText) || sectionNames(baseText) !== sectionNames(candidateText);
  const nestedTags = Array.from(candidateText.matchAll(CODE_SECTION), ([, name = "", body = ""]) => (TAG_LINE.test(body) ? [`${name} holds a line that opens or closes another section`] : [])).flat();
  return [...(isLayoutChanged ? [`${AGENT_RULES_PATH} changed outside its code_ sections, or a section was added, renamed, or removed`] : []), ...nestedTags];
}

export function rulesThatDoNotRun(tree: string): string[] {
  const sampleDirectory = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "rules-sample-")));
  try {
    for (const [fileName, text] of Object.entries(LINT_SAMPLES)) fs.writeFileSync(path.join(sampleDirectory, fileName), text);
    const { unjudged } = lintFindings({ root: sampleDirectory, files: Object.keys(LINT_SAMPLES), targets: undefined, isTypeAware: true, timeoutMs: LINT_TIMEOUT_MS, ruleSet: ruleSetIn(path.join(tree, path.dirname(OXLINT_CONFIG_PATH))) });
    return unjudged.map(({ engine, explanation }: { engine: string; explanation: string }) => `${engine} cannot run these rules: ${explanation}`);
  } finally {
    fs.rmSync(sampleDirectory, { recursive: true, force: true });
  }
}

function alwaysOnRules(): Set<string> {
  const packageRoot = npmGlobalRoots().find((globalRoot: string) => fs.existsSync(path.join(globalRoot, "oxlint", "bin", "oxlint")));
  if (!packageRoot) throw new Error("Oxlint is not installed, so nothing can tell which rules are always on");
  const listing = execFileSync(process.execPath, [path.join(packageRoot, "oxlint", "bin", "oxlint"), "--rules", "-f", "json"], { encoding: "utf8", timeout: LINT_TIMEOUT_MS, maxBuffer: 16 * 1024 * 1024 });
  return new Set((JSON.parse(listing) as { value: string; category: string }[]).filter(({ category }) => category === "correctness").map(({ value }) => value));
}

function parseJson<Parsed>(texts: FileTexts, file: string): Parsed {
  try {
    return JSON.parse(texts.get(file) ?? "") as Parsed;
  } catch (error) {
    throw new Error(`${file} is missing or not plain JSON: ${(error as Error).message}`);
  }
}

function loosenedRules(base: FileTexts, candidate: FileTexts): string[] {
  return [
    ...loosenedOxlintRules(parseJson(base, OXLINT_CONFIG_PATH), parseJson(candidate, OXLINT_CONFIG_PATH)),
    ...loosenedRuffRules(parseJson(base, RUFF_RULES_PATH), parseJson(candidate, RUFF_RULES_PATH)),
  ];
}

const ruleSeverity = (setting: unknown): number => {
  const severity = Array.isArray(setting) ? setting[0] : setting;
  return typeof severity === "number" ? SEVERITIES.findIndex((_name, level) => level === severity) : SEVERITIES.indexOf(String(severity));
};
const isLimit = (limit: unknown): limit is number => Number.isSafeInteger(limit) && Number(limit) >= 0;
const optionsOf = (setting: unknown): unknown[] => (Array.isArray(setting) ? setting.slice(1) : []);
const withoutNumbers = (options: unknown): string => JSON.stringify(options, (_key, value: unknown) => (typeof value === "number" ? 0 : value));
const numbersIn = (options: unknown): number[] => {
  const numbers: number[] = [];
  JSON.stringify(options, (_key, value: unknown) => {
    if (typeof value === "number") numbers.push(value);
    return value;
  });
  return numbers;
};

function loosenedOxlintRules(base: OxlintConfig, candidate: OxlintConfig): string[] {
  const { rules: baseRules = {}, plugins: basePlugins = [], ...baseSettings } = base;
  const { rules: candidateRules = {}, plugins: candidatePlugins = [], ...candidateSettings } = candidate;
  const problems = Object.entries(baseRules).flatMap(([rule, setting]) => {
    const next = candidateRules[rule];
    if (next === undefined) return [`${rule} was dropped`];
    if (ruleSeverity(next) < ruleSeverity(setting)) return [`${rule} has a lower severity`];
    if (withoutNumbers(optionsOf(next)) !== withoutNumbers(optionsOf(setting))) return [`${rule} has other options; only its numbers may change`];
    const limits = numbersIn(optionsOf(setting));
    return numbersIn(optionsOf(next)).some((limit, index) => !isLimit(limit) || limit > (limits[index] ?? 0)) ? [`${rule} has a higher limit, or one that is no whole number`] : [];
  });
  const shortName = (rule: string): string => rule.slice(rule.lastIndexOf("/") + 1);
  const knownNames = new Set(Object.keys(baseRules).map(shortName));
  const addedRules = Object.keys(candidateRules).filter((rule) => !Object.hasOwn(baseRules, rule));
  const addedWithOptions = addedRules.filter((rule) => optionsOf(candidateRules[rule]).length > 0);
  const alwaysOn = addedWithOptions.length > 0 ? alwaysOnRules() : new Set<string>();
  const { rules: standardRules = {} } = JSON.parse(fs.readFileSync(STANDARD_OXLINT_PATH, "utf8")) as OxlintConfig;
  const hasStandardOptions = (rule: string): boolean => JSON.stringify(optionsOf(candidateRules[rule])) === JSON.stringify(optionsOf(standardRules[rule]));
  return [
    ...problems,
    ...addedRules.filter((rule) => knownNames.has(shortName(rule))).map((rule) => `${rule} sets a rule again that is already set`),
    ...addedWithOptions.filter((rule) => alwaysOn.has(shortName(rule)) && !hasStandardOptions(rule)).map((rule) => `${rule} is always on, so options could narrow it; only those in standard/oxlint.json are allowed`),
    ...basePlugins.filter((plugin) => !candidatePlugins.includes(plugin)).map((plugin) => `the ${plugin} plugin was dropped`),
    ...(JSON.stringify(baseSettings) === JSON.stringify(candidateSettings) ? [] : [`${OXLINT_CONFIG_PATH} changed beyond its plugins and rules`]),
  ];
}

function loosenedRuffRules(base: RuffRules, candidate: RuffRules): string[] {
  const { limitRules, generalRules, limits, settings, ...unknownSettings } = candidate;
  const droppedCodes = [...base.limitRules.filter((code) => !limitRules.includes(code)), ...base.generalRules.filter((code) => !generalRules.includes(code))];
  const highestLimit = (name: string): number => base.limits[name] ?? RUFF_DEFAULT_LIMITS[name] ?? -1;
  return [
    ...droppedCodes.map((code) => `${code} was dropped`),
    ...[...limitRules, ...generalRules].filter((code) => !RUFF_CODE.test(code)).map((code) => `${code} is not a Ruff rule code`),
    ...Object.keys(base.limits).filter((name) => !Object.hasOwn(limits, name)).map((name) => `the limit ${name} was dropped`),
    ...Object.entries(limits).filter(([name, limit]) => !isLimit(limit) || limit > highestLimit(name)).map(([name]) => `${name} is higher than now, no whole number, or not a limit Ruff knows`),
    ...(JSON.stringify(settings) === JSON.stringify(base.settings) ? [] : [`the settings in ${RUFF_RULES_PATH} changed; only its rules and limits may`]),
    ...Object.keys(unknownSettings).map((name) => `${RUFF_RULES_PATH} has an unknown setting ${name}`),
  ];
}

export const codeSectionsIn = (tree: string): string => codeSections(fs.readFileSync(path.join(tree, AGENT_RULES_PATH), "utf8")).join("\n");

export function targetBytes(tree: string, targets: string[]): number {
  return targets.includes(RULES_TARGET) ? rulesBytes(surfaceTexts(tree)) : markdownBytes(path.join(tree, SKILLS_PATH), targets);
}

export function targetTexts(tree: string, targets: string[]): string[] {
  return targets.includes(RULES_TARGET) ? [...surfaceTexts(tree).values()] : targets.flatMap((skill) => textsUnder(path.join(tree, SKILLS_PATH, skill)));
}

export function isTargetIn(tree: string, target: string): boolean {
  if (target === RULES_TARGET) return surfaceTexts(tree).size === RULES_SURFACE.length;
  return fs.existsSync(path.join(tree, SKILLS_PATH, target, "SKILL.md"));
}
