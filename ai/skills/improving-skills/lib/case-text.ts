import fs from "node:fs";
import path from "node:path";
import { stateDirectory } from "./ledger.ts";
import { attemptDirectory, filesUnder } from "./skill-tree.ts";

const COPIED_WORDS_IN_A_ROW = 6;
const COPIES_SHOWN = 10;
const FILE_NAME = /[\w./~$-]+\.(?:md|mjs|js|ts|sh|json|yaml)\b/g;

export const textsUnder = (directory: string): string[] => filesUnder(directory).map((file) => fs.readFileSync(file, "utf8"));
export const versionTextPath = (traceDirectory: string): string => `${traceDirectory}.txt`;
const shownTraces = (attempt: string): string => path.join(attemptDirectory(attempt), "candidate", "traces");
const shownVersionTextPath = (attempt: string): string => path.join(attemptDirectory(attempt), "shown-version.txt");

export function withoutHiddenCaseNames(text: string, skill: string): string {
  const directory = path.join(stateDirectory(), "cases", skill, "heldout");
  const caseNames = fs.existsSync(directory) ? fs.readdirSync(directory).sort() : [];
  const longestFirst = [...caseNames].sort((first, second) => second.length - first.length);
  return longestFirst.reduce((shownText, caseName) => shownText.replaceAll(caseName, `hidden case ${caseNames.indexOf(caseName) + 1}`), text);
}

export function showTraces(attempt: string, traceDirectory: string): void {
  if (!fs.existsSync(traceDirectory)) return;
  fs.cpSync(traceDirectory, shownTraces(attempt), { recursive: true });
  if (fs.existsSync(versionTextPath(traceDirectory))) fs.copyFileSync(versionTextPath(traceDirectory), shownVersionTextPath(attempt));
}

function* wordRuns(text: string): Generator<string> {
  const words = text.replace(/\\[nrt]/g, " ").replace(FILE_NAME, " ").toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
  for (let start = 0; start + COPIED_WORDS_IN_A_ROW <= words.length; start++) yield words.slice(start, start + COPIED_WORDS_IN_A_ROW).join(" ");
}

function without(runs: Set<string>, knownTexts: string[]): Set<string> {
  const remaining = new Set(runs);
  for (const text of knownTexts) for (const run of wordRuns(text)) remaining.delete(run);
  return remaining;
}

function repeatedIn(directories: string[], runs: Set<string>): string[] {
  return directories.flatMap(filesUnder).flatMap((file) => [...wordRuns(fs.readFileSync(file, "utf8"))].filter((run) => runs.has(run)));
}

function traceDirectoriesOf(skill: string): string[] {
  const directory = path.join(stateDirectory(), "traces", skill);
  if (!fs.existsSync(directory)) return [];
  return fs.readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => path.join(directory, entry.name));
}

function copiesFromTraces(traceDirectory: string, versionText: string, newRuns: Set<string>): string[] {
  return repeatedIn([traceDirectory], without(newRuns, fs.existsSync(versionText) ? [fs.readFileSync(versionText, "utf8")] : []));
}

export function assertNothingCopied(attempt: string, skills: string[], publicTexts: string[], newTexts: string[]): void {
  const newRuns = without(new Set(newTexts.flatMap((text) => [...wordRuns(text)])), publicTexts);
  const privateDirectories = [
    ...skills.flatMap((skill) => ["tuning", "heldout"].map((caseSet) => path.join(stateDirectory(), "cases", skill, caseSet))),
    path.join(attemptDirectory(attempt), "candidate", "tuning-cases"),
  ];
  const copies = new Set([
    ...repeatedIn(privateDirectories, newRuns),
    ...copiesFromTraces(shownTraces(attempt), shownVersionTextPath(attempt), newRuns),
    ...skills.flatMap(traceDirectoriesOf).flatMap((directory) => copiesFromTraces(directory, versionTextPath(directory), newRuns)),
  ]);
  if (copies.size > 0) throw new Error(`the change repeats text copied from a private case or trace, and the repo is public; say it in other words, then measure again:\n${[...copies].slice(0, COPIES_SHOWN).join("\n")}`);
}
