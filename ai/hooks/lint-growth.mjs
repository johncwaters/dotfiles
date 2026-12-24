import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { readGitOutput } from "./git-probes.mjs";
import { isLintablePath, isLinterConfigPath, isTypeConfigPath, lintFindings, UNPARSED_RULE } from "./lint-engines.mjs";
import { describeSessionOwnership } from "./repo-ownership.mjs";

const ENGINE_TIMEOUT_MS = 60_000;
const MAX_SHOWN_RULES = 10;
const MAX_SHOWN_FINDINGS = 5;

function listed(output) {
  return output.split("\0").filter((entry) => entry !== "");
}

function checkOutTree(repositoryTop, tree, directory) {
  const environment = { ...process.env, GIT_INDEX_FILE: `${directory}.index`, GIT_LFS_SKIP_SMUDGE: "1" };
  fs.mkdirSync(directory);
  readGitOutput(repositoryTop, ["read-tree", tree], { env: environment });
  readGitOutput(repositoryTop, ["checkout-index", "--all", `--prefix=${directory}/`], { env: environment });
  fs.rmSync(path.join(directory, ".eslintignore"), { force: true });
  return directory;
}

function linkIgnoredEntries(repositoryTop, directory, ignoredEntries) {
  for (const ignoredEntry of ignoredEntries) {
    const linkPath = path.join(directory, ignoredEntry);
    if (!fs.existsSync(path.dirname(linkPath)) || fs.existsSync(linkPath)) continue;
    const livePath = path.join(repositoryTop, ignoredEntry);
    if (path.basename(ignoredEntry) === "node_modules") {
      linkInstalledPackages(repositoryTop, directory, livePath, linkPath);
      continue;
    }
    fs.symlinkSync(livePath, linkPath);
  }
}

function linkInstalledPackages(repositoryTop, directory, livePath, linkPath) {
  fs.mkdirSync(linkPath);
  for (const entry of fs.readdirSync(livePath, { withFileTypes: true })) {
    const entryPath = path.join(livePath, entry.name);
    const entryLinkPath = path.join(linkPath, entry.name);
    if (entry.isDirectory() && entry.name.startsWith("@")) {
      linkInstalledPackages(repositoryTop, directory, entryPath, entryLinkPath);
      continue;
    }
    const workspacePath = entry.isSymbolicLink() ? path.relative(repositoryTop, path.resolve(livePath, fs.readlinkSync(entryPath))) : "";
    const isWorkspacePackage = workspacePath !== "" && !workspacePath.split(path.sep).some((segment) => segment === ".." || segment === "node_modules");
    fs.symlinkSync(isWorkspacePackage ? path.join(directory, workspacePath) : entryPath, entryLinkPath);
  }
}

function copyConfigs(sourceDirectory, destinationDirectory, configPaths) {
  for (const configPath of configPaths) {
    const sourcePath = path.join(sourceDirectory, configPath);
    const destinationPath = path.join(destinationDirectory, configPath);
    fs.rmSync(destinationPath, { force: true });
    if (!fs.existsSync(sourcePath)) continue;
    fs.mkdirSync(path.dirname(destinationPath), { recursive: true });
    fs.copyFileSync(sourcePath, destinationPath);
  }
}

function changedPathsBetween(repositoryTop, beforeTree, afterTree) {
  return listed(readGitOutput(repositoryTop, ["diff-tree", "-r", "-z", "--name-only", "--no-renames", beforeTree, afterTree]));
}

function isUnder(filePath, ownedRoot) {
  return ownedRoot === "." || filePath === ownedRoot || filePath.startsWith(`${ownedRoot}/`);
}

function lintPasses(repositoryTop, changedPaths) {
  const described = describeSessionOwnership(repositoryTop);
  const ownedRoots = described?.ownership === "owned" ? ["."] : (described?.ownedPaths ?? []).map((pathGlob) => pathGlob.replace(/\/\*\*$/, ""));
  const isOwned = (filePath) => ownedRoots.some((ownedRoot) => isUnder(filePath, ownedRoot));
  const ownedFiles = changedPaths.filter(isOwned);
  const foreignFiles = changedPaths.filter((filePath) => !isOwned(filePath));
  return [{ files: ownedFiles, targets: ownedRoots, isBlocking: true }, { files: foreignFiles, isBlocking: false }].filter(({ files }) => files.length > 0);
}

function findingsByRule(findings) {
  return Map.groupBy(findings, ({ rule }) => rule);
}

function totalWeightOf(findings) {
  return findings.reduce((total, { weight }) => total + weight, 0);
}

function grownFindings(beforeFindings, afterFindings) {
  const identityOf = (finding) => `${finding.path}\0${finding.message.replace(/\d+/g, "")}`;
  const earlierByIdentity = Map.groupBy(beforeFindings, identityOf);
  return afterFindings
    .map((finding) => ({ finding, growth: finding.weight - (earlierByIdentity.get(identityOf(finding))?.shift()?.weight ?? 0) }))
    .filter(({ growth }) => growth > 0)
    .sort((left, right) => right.growth - left.growth)
    .map(({ finding }) => finding);
}

function netNewRules(beforeFindings, afterFindings) {
  const beforeByRule = findingsByRule(beforeFindings);
  return [...findingsByRule(afterFindings)].flatMap(([rule, ruleFindings]) => {
    const earlierFindings = beforeByRule.get(rule) ?? [];
    const addedCount = totalWeightOf(ruleFindings) - totalWeightOf(earlierFindings);
    if (addedCount <= 0) return [];
    const shownFindings = grownFindings(earlierFindings, ruleFindings).slice(0, MAX_SHOWN_FINDINGS);
    return [{ rule, addedCount, reason: [`Lint guard: ${addedCount} net-new ${rule}`, ...shownFindings.map((finding) => `  ${finding.path}:${finding.line} ${finding.message}`)].join("\n") }];
  });
}

function shownReasons(netNew) {
  const reasons = netNew.map(({ reason }) => reason);
  if (reasons.length <= MAX_SHOWN_RULES) return reasons;
  return [...reasons.slice(0, MAX_SHOWN_RULES), `Lint guard: ${reasons.length - MAX_SHOWN_RULES} more rules grew`];
}

function comparePass({ files, targets, isBlocking, ruleSet }, beforeDirectory, afterDirectory) {
  const lintTree = (root) => lintFindings({ root, files, targets, isTypeAware: true, timeoutMs: ENGINE_TIMEOUT_MS, ruleSet });
  const after = lintTree(afterDirectory);
  if (after.findings.length === 0) return { isBlocking, netNew: [], unjudged: after.unjudged };
  const before = lintTree(beforeDirectory);
  const isUnjudgedAfter = ({ engine, explanation }) => after.unjudged.some((failure) => failure.engine === engine && failure.explanation === explanation);
  const failedEngines = new Set(before.unjudged.filter((failure) => !isUnjudgedAfter(failure)).map(({ engine }) => engine));
  const unparsedPaths = new Set(before.findings.filter(({ rule }) => rule === UNPARSED_RULE).map((finding) => finding.path));
  const isComparable = (finding) => !failedEngines.has(finding.engine) && (finding.rule === UNPARSED_RULE || !unparsedPaths.has(finding.path));
  const unparsedNotes = [...unparsedPaths].map((unparsedPath) => ({ engine: "comparison", explanation: `${unparsedPath} did not parse before this change` }));
  return {
    isBlocking,
    netNew: netNewRules(before.findings, after.findings.filter(isComparable)),
    unjudged: [...after.unjudged, ...before.unjudged, ...unparsedNotes],
  };
}

function reasonsOf(comparisons) {
  return comparisons.flatMap(({ netNew }) => shownReasons(netNew));
}

function compareTrees(repositoryTop, trees, changedPaths, workDirectory, ruleSet) {
  const ignoredEntries = listed(readGitOutput(repositoryTop, ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"])).map((entry) => entry.replace(/\/$/, ""));
  const beforeDirectory = checkOutTree(repositoryTop, trees.before, path.join(workDirectory, "before"));
  const afterDirectory = checkOutTree(repositoryTop, trees.after, path.join(workDirectory, "after"));
  copyConfigs(beforeDirectory, afterDirectory, changedPaths.filter(isLinterConfigPath));
  copyConfigs(afterDirectory, beforeDirectory, changedPaths.filter(isTypeConfigPath));
  for (const directory of [beforeDirectory, afterDirectory]) linkIgnoredEntries(repositoryTop, directory, ignoredEntries);
  const comparisons = lintPasses(repositoryTop, changedPaths.filter(isLintablePath)).map((pass) => comparePass({ ...pass, ruleSet }, beforeDirectory, afterDirectory));
  return {
    netNew: comparisons.flatMap(({ netNew }) => netNew),
    refusals: reasonsOf(comparisons.filter(({ isBlocking }) => isBlocking)),
    advice: reasonsOf(comparisons.filter(({ isBlocking }) => !isBlocking)),
    unjudged: [...new Set(comparisons.flatMap(({ unjudged }) => unjudged).map(({ engine, explanation }) => `${engine}: ${explanation}`))],
  };
}

export function lintGrowth(repositoryTop, beforeTree, afterTree, ruleSet) {
  const changedPaths = changedPathsBetween(repositoryTop, beforeTree, afterTree);
  if (!changedPaths.some(isLintablePath)) return { netNew: [], refusals: [], advice: [], unjudged: [] };
  const workDirectory = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "lint-growth-")));
  try {
    return compareTrees(repositoryTop, { before: beforeTree, after: afterTree }, changedPaths, workDirectory, ruleSet);
  } catch (comparisonError) {
    return { netNew: [], refusals: [], advice: [], unjudged: [`tree comparison: ${comparisonError.message.split("\n")[0]}`] };
  } finally {
    fs.rmSync(workDirectory, { recursive: true, force: true });
  }
}
