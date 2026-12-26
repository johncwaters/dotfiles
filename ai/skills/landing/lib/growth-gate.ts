import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describeSessionOwnership } from "../../../hooks/repo-ownership.mjs";
import type { Git } from "./git.ts";

export class GrowthFound extends Error {
  readonly reasons: string[];

  constructor(reasons: string[]) {
    super(`the reviewed diff grows a rule:\n${reasons.join("\n")}`);
    this.name = "GrowthFound";
    this.reasons = reasons;
  }
}

type ProgramVerdict = { source: string; refusals: { text: string }[]; unjudged: string[] };

const PROGRAM_HASH_SCRIPT = path.join(import.meta.dirname, "..", "..", "..", "..", "agent-lint", "source-hash.sh");
const INSTALL_ADVICE = "run bash ~/.dotfiles/agent-lint/install.sh";

function isBuiltFromThisCheckout(verdict: ProgramVerdict): boolean {
  if (!fs.existsSync(PROGRAM_HASH_SCRIPT)) return true;
  const hashing = spawnSync("bash", [PROGRAM_HASH_SCRIPT], { encoding: "utf8" });
  return hashing.status === 0 && hashing.stdout.trim() === verdict.source;
}

function nothingJudged(cause: string): GrowthFound {
  return new GrowthFound([`ERROR: agent-lint judged nothing, so this diff cannot be stamped: ${cause}`]);
}

function foldersLintedWhole(repoRoot: string): string[] {
  const described = describeSessionOwnership(repoRoot) as { ownership: string; ownedPaths: string[] } | null;
  if (described?.ownership === "owned") return ["."];
  return (described?.ownedPaths ?? []).map((pathGlob) => pathGlob.replace(/\/\*\*$/, ""));
}

function programVerdict(repoRoot: string, headTree: string, pinnedTree: string): ProgramVerdict {
  const searchPath = [process.env.PATH, path.join(os.homedir(), ".local", "bin")].filter(Boolean).join(path.delimiter);
  const wholeFolders = foldersLintedWhole(repoRoot).flatMap((folder) => ["--whole", folder]);
  const run = spawnSync("agent-lint", ["commit", "--base", headTree, "--head", pinnedTree, ...wholeFolders, "--json"], { cwd: repoRoot, encoding: "utf8", env: { ...process.env, PATH: searchPath }, maxBuffer: Infinity });
  if (run.error || run.status === null || run.status > 1) {
    throw nothingJudged(run.error ? `it did not start (${run.error.message}); ${INSTALL_ADVICE}` : run.stderr.trim());
  }
  const verdict = JSON.parse(run.stdout) as ProgramVerdict;
  if (!isBuiltFromThisCheckout(verdict)) throw nothingJudged(`the installed build is older or newer than its source, so a rule may be missing from it; ${INSTALL_ADVICE}`);
  return verdict;
}

export function refuseGrowth(git: Git, pinnedTree: string): string[] {
  const repoRoot = git.run(["rev-parse", "--show-toplevel"]).stdout.trim();
  const headTree = git.isHeadUnborn() ? git.run(["hash-object", "-t", "tree", os.devNull]).stdout.trim() : "HEAD";
  const verdict = programVerdict(repoRoot, headTree, pinnedTree);
  if (verdict.refusals.length > 0) throw new GrowthFound(verdict.refusals.map(({ text }) => text));
  return verdict.unjudged.map((explanation) => `lint gate did not judge: ${explanation}`);
}
