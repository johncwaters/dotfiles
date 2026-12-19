import { spawnSync } from "node:child_process";
import path from "node:path";
import { commentLinesOnlyInAfter } from "./comment-scanner.mjs";
import { growthReasonLines, GROWTH_RULES, isRuleInScope } from "./growth-rules.mjs";

const STAMP_RULES = GROWTH_RULES.filter((rule) => !rule.isEditOnly);
const MAX_SCANNED_FILE_BYTES = 1024 * 1024;

const REGULAR_FILE_MODES = new Set(["100644", "100755"]);

function runGit(repositoryTop, args) {
  const gitRun = spawnSync("git", ["-C", repositoryTop, ...args], { encoding: "utf8", maxBuffer: 64 * MAX_SCANNED_FILE_BYTES });
  if (gitRun.status !== 0) throw new Error(`git ${args[0]} failed: ${gitRun.stderr?.trim() || gitRun.error?.message}`);
  return gitRun.stdout;
}

function changedEntries(repositoryTop, beforeTree, afterTree) {
  const fields = runGit(repositoryTop, ["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", beforeTree, afterTree]).split("\0");
  const headers = fields.filter((field, index) => index % 2 === 0 && field !== "");
  return headers.map((header, index) => {
    const [beforeMode, afterMode, beforeOid, afterOid] = header.slice(1).split(" ");
    return { repositoryPath: fields[index * 2 + 1], sides: [{ mode: beforeMode, oid: beforeOid }, { mode: afterMode, oid: afterOid }] };
  });
}

function readSide(repositoryTop, { mode, oid }) {
  if (!REGULAR_FILE_MODES.has(mode)) return "";
  if (Number(runGit(repositoryTop, ["cat-file", "-s", oid])) > MAX_SCANNED_FILE_BYTES) return null;
  return runGit(repositoryTop, ["cat-file", "blob", oid]);
}

function readChange(repositoryTop, { repositoryPath, sides }) {
  const [before, after] = sides.map((side) => readSide(repositoryTop, side));
  return before === null || after === null ? [] : [{ repositoryPath, before, after }];
}

function occurrencesOf(document, line) {
  return document.split("\n").filter((documentLine) => documentLine.trim() === line.trim()).length;
}

function newlyWrittenCount(samples, before, after) {
  const distinctSamples = [...new Set(samples)];
  return distinctSamples.reduce((total, sample) => total + Math.max(0, occurrencesOf(after, sample) - occurrencesOf(before, sample)), 0);
}

function fileGrowth(rule, repositoryTop, { repositoryPath, before, after }) {
  const syntax = rule.syntaxFor(repositoryPath);
  if (!syntax) return { added: 0, samples: [] };
  const beforeLines = rule.scanLines(before, syntax);
  const afterLines = rule.scanLines(after, syntax);
  const samples = commentLinesOnlyInAfter(beforeLines, afterLines);
  const grownCount = afterLines.length - beforeLines.length;
  const added = rule.needsSample ? Math.min(grownCount, newlyWrittenCount(samples, before, after)) : grownCount;
  const hasDifference = added !== 0 || samples.length > 0;
  if (!hasDifference || !isRuleInScope(rule, path.join(repositoryTop, repositoryPath))) return { added: 0, samples: [] };
  return { added, samples: samples.map((sample) => ({ repositoryPath, sample })) };
}

function ruleGrowth(rule, repositoryTop, changes) {
  const growths = changes.map((change) => fileGrowth(rule, repositoryTop, change));
  const added = growths.reduce((total, growth) => total + growth.added, 0);
  const samples = growths.flatMap((growth) => growth.samples);
  if (added <= 0) return [];
  const grownPaths = changes.filter((change, index) => growths[index].added > 0).map(({ repositoryPath }) => repositoryPath);
  const reason = [`${rule.title} (${grownPaths.slice(0, 3).join(", ")})`, ...growthReasonLines(rule, added, samples.map(({ sample }) => sample))].join("\n");
  return [{ name: rule.name, added, samples, reason }];
}

export function grownRules(repositoryTop, beforeTree, afterTree) {
  const changes = changedEntries(repositoryTop, beforeTree, afterTree)
    .filter(({ repositoryPath }) => STAMP_RULES.some((rule) => rule.syntaxFor(repositoryPath)))
    .flatMap((entry) => readChange(repositoryTop, entry));
  return STAMP_RULES.flatMap((rule) => ruleGrowth(rule, repositoryTop, changes));
}
