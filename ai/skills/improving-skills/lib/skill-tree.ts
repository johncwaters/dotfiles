import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { stateDirectory } from "./ledger.ts";

export const SKILLS_PATH = "ai/skills";
export const OWN_SKILL = "improving-skills";
export const LINT_RULES_PATH = path.join("agent-lint", "tools");
export const EXPORTED_PATHS = ["ai", "agent-lint", "profiles", "GLOSSARY.md"];
const REWRITTEN_EXTENSIONS = new Set([".md", ".ts", ".mjs", ".js", ".sh"]);

export type Attempt = { attempt: string; skill: string; baseCommit: string };

export function git(args: string[], cwd: string = process.cwd()): string {
  return execFileSync("git", args, { cwd, encoding: "utf8", maxBuffer: 256 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"] }).trimEnd();
}

export function exportTree(revision: string, destination: string): void {
  fs.mkdirSync(destination, { recursive: true });
  const root = git(["rev-parse", "--show-toplevel"]);
  const pathsAtRevision = git(["ls-tree", "--name-only", revision, "--", ...EXPORTED_PATHS], root).split("\n");
  const archive = execFileSync("git", ["archive", revision, ...pathsAtRevision], { cwd: root, maxBuffer: 256 * 1024 * 1024 });
  execFileSync("tar", ["-x", "-C", destination], { input: archive });
}

export function filesUnder(directory: string): string[] {
  if (!fs.existsSync(directory)) return [];
  if (fs.statSync(directory).isFile()) return [directory];
  return fs.readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.name !== "node_modules").flatMap((entry) => {
    const entryPath = path.join(directory, entry.name);
    return entry.isDirectory() ? filesUnder(entryPath) : [entryPath];
  }).sort();
}

export function hashFiles(root: string, files: string[]): string {
  const hash = createHash("sha256");
  for (const file of files) hash.update(`${path.relative(root, file)}\0`).update(fs.readFileSync(file)).update("\0");
  return hash.digest("hex");
}

export function skillNames(skillsDirectory: string): string[] {
  return fs.readdirSync(skillsDirectory).filter((name) => fs.existsSync(path.join(skillsDirectory, name, "SKILL.md"))).sort();
}

export function contentHash(skillsDirectory: string, skills: string[]): string {
  return hashFiles(skillsDirectory, [...skills].sort().flatMap((skill) => filesUnder(path.join(skillsDirectory, skill))));
}

export function markdownBytes(skillsDirectory: string, skills: string[]): number {
  return skills.flatMap((skill) => filesUnder(path.join(skillsDirectory, skill)))
    .filter((file) => file.endsWith(".md"))
    .reduce((bytes, file) => bytes + fs.statSync(file).size, 0);
}

export function touchedSkills(baseSkillsDirectory: string, candidateSkillsDirectory: string): string[] {
  const names = new Set([...fs.readdirSync(baseSkillsDirectory), ...fs.readdirSync(candidateSkillsDirectory)]);
  const touched = [...names].sort((first, second) => first.localeCompare(second)).filter((name) => contentHash(baseSkillsDirectory, [name]) !== contentHash(candidateSkillsDirectory, [name]));
  const forbidden = touched.filter((name) => name === OWN_SKILL || !fs.existsSync(path.join(baseSkillsDirectory, name, "SKILL.md")));
  if (forbidden.length > 0) throw new Error(`the loop may not add or edit: ${forbidden.join(", ")}`);
  return touched;
}

export function assertHouseRules({ baseDirectory, candidateDirectory }: { baseDirectory: string; candidateDirectory: string }): void {
  const profilesDirectory = path.join(candidateDirectory, "profiles");
  const skillRoots = [path.join(candidateDirectory, SKILLS_PATH), ...fs.readdirSync(profilesDirectory).map((profile) => path.join(profilesDirectory, profile, "skills"))];
  const skillDirectories = skillRoots.filter((root) => fs.existsSync(root)).flatMap((root) => skillNames(root).map((name) => path.join(root, name)));
  const lint = spawnSync(process.execPath, [path.join(baseDirectory, "ai", "hooks", "skill-lint.mjs"), ...skillDirectories], { cwd: candidateDirectory, encoding: "utf8" });
  if (lint.status === null) throw new Error("the skill linter did not finish, so nothing was judged; run the same command again");
  if (lint.status !== 0) throw new Error(`the candidate breaks the skill rules, so it could not land; fix it, then measure again:\n${lint.stdout}${lint.stderr}`);
}

export function attemptDirectory(attempt: string): string {
  return path.join(stateDirectory(), "work", attempt);
}

export function tracesDirectory(target: string, hash: string): string {
  return path.join(stateDirectory(), "traces", target, hash.slice(0, 16));
}

export function readAttempt(attempt: string): Attempt & { directory: string; baseDirectory: string; baseSkills: string; candidateDirectory: string; candidateSkills: string } {
  const directory = attemptDirectory(attempt);
  const record = JSON.parse(fs.readFileSync(path.join(directory, "attempt.json"), "utf8")) as Attempt;
  const baseDirectory = path.join(directory, "base");
  const candidateDirectory = path.join(directory, "candidate");
  return { ...record, directory, baseDirectory, baseSkills: path.join(baseDirectory, SKILLS_PATH), candidateDirectory, candidateSkills: path.join(candidateDirectory, SKILLS_PATH) };
}

function pointAtBundle(text: string, bundleDirectory: string): string {
  return text
    .replace(/(?:~|\$HOME|\$\{HOME\})\/\.claude\/(skills|workflows|hooks|agents)\//g, `${bundleDirectory}/$1/`)
    .replace(/~\/\.claude\/(MODELS|AGENTS)\.md/g, `${bundleDirectory}/$1.md`)
    .replace(/~\/\.dotfiles\/GLOSSARY\.md/g, `${bundleDirectory}/GLOSSARY.md`)
    .replace(/~\/\.dotfiles\/ai\//g, `${bundleDirectory}/`);
}

export function createBundle(baseDirectory: string, skillsDirectory: string, bundleDirectory: string): void {
  fs.cpSync(path.join(baseDirectory, "ai"), bundleDirectory, { recursive: true, filter: (source) => source !== path.join(baseDirectory, SKILLS_PATH) });
  fs.cpSync(skillsDirectory, path.join(bundleDirectory, "skills"), { recursive: true, filter: (source) => path.basename(source) !== "node_modules" });
  fs.copyFileSync(path.join(baseDirectory, "GLOSSARY.md"), path.join(bundleDirectory, "GLOSSARY.md"));
  if (fs.existsSync(path.join(baseDirectory, LINT_RULES_PATH))) fs.cpSync(path.join(baseDirectory, LINT_RULES_PATH), path.join(bundleDirectory, "..", LINT_RULES_PATH), { recursive: true });
  fs.mkdirSync(path.join(bundleDirectory, ".claude-plugin"), { recursive: true });
  fs.writeFileSync(path.join(bundleDirectory, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "dotfiles", version: "0.0.0", description: "Shared skills under measurement" }));
  for (const file of filesUnder(bundleDirectory).filter((bundledFile) => REWRITTEN_EXTENSIONS.has(path.extname(bundledFile)))) {
    const text = fs.readFileSync(file, "utf8");
    const rewritten = pointAtBundle(text, bundleDirectory);
    if (rewritten !== text) fs.writeFileSync(file, rewritten);
  }
}
