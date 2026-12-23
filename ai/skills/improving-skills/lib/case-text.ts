import fs from "node:fs";
import path from "node:path";
import { stateDirectory } from "./ledger.ts";
import { attemptDirectory, filesUnder } from "./skill-tree.ts";

const COPIED_WORDS_IN_A_ROW = 6;
const COPIES_SHOWN = 10;
const FILE_NAME = /[\w./~$-]+\.(?:md|mjs|js|ts|sh|json|yaml)\b/g;

export const textsUnder = (directory: string): string[] => filesUnder(directory).map((file) => fs.readFileSync(file, "utf8"));
export const versionTextPath = (traceDirectory: string): string => `${traceDirectory}.txt`;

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

function copiesFromTraces(traceDirectory: string, newRuns: Set<string>): string[] {
  const versionText = versionTextPath(traceDirectory);
  return repeatedIn([traceDirectory], without(newRuns, fs.existsSync(versionText) ? [fs.readFileSync(versionText, "utf8")] : []));
}

export function assertNothingCopied(attempt: string, skills: string[], publicTexts: string[], newTexts: string[]): void {
  const newRuns = without(new Set(newTexts.flatMap((text) => [...wordRuns(text)])), publicTexts);
  const privateDirectories = [
    ...skills.flatMap((skill) => ["tuning", "heldout"].map((caseSet) => path.join(stateDirectory(), "cases", skill, caseSet))),
    ...["tuning-cases", "traces"].map((shownToProposer) => path.join(attemptDirectory(attempt), "candidate", shownToProposer)),
  ];
  const copies = new Set([...repeatedIn(privateDirectories, newRuns), ...skills.flatMap(traceDirectoriesOf).flatMap((directory) => copiesFromTraces(directory, newRuns))]);
  if (copies.size > 0) throw new Error(`the change repeats text copied from a private case or trace, and the repo is public; say it in other words, then measure again:\n${[...copies].slice(0, COPIES_SHOWN).join("\n")}`);
}
