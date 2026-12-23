import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { tagFormatPattern } from "./tag-format.ts";

const COMMAND_TIMEOUT_MS = 60000;
const MAX_CAPTURED_BYTES = 64 * 1024 * 1024;
const MAX_SURVEY_CHARACTERS = 22000;
const MAX_SECTION_CHARACTERS = 2500;
const MAX_LINE_CHARACTERS = 300;
const MAX_LISTED_RUNS = 50;
const RUN_FIELDS = "workflowName,event,status,conclusion,url";

type Command = { title: string; stdout: string; stderr: string; failure: string };
type Section = { title: string; text: string; failure?: string; maxCharacters?: number; maxLineCharacters?: number };
type ReleaseProfile = Record<"versioning" | "changelog" | "git", Record<string, unknown> | undefined>;

let remainingCharacters = MAX_SURVEY_CHARACTERS;

function printSection({ title, text, failure = "", maxCharacters = MAX_SECTION_CHARACTERS, maxLineCharacters = MAX_LINE_CHARACTERS }: Section): void {
  const heading = `== ${title}${failure && ` [failed: ${failure}]`}\n`;
  const limit = Math.max(0, Math.min(maxCharacters, remainingCharacters));
  const shownLines: string[] = [];
  const lines = text.trimEnd().split("\n");
  let shownCharacters = 0;
  for (const line of lines) {
    const shownLine = line.length > maxLineCharacters ? `${line.slice(0, maxLineCharacters)} [cut: long line]` : line;
    shownCharacters += shownLine.length + 1;
    if (shownCharacters > limit) break;
    shownLines.push(shownLine);
  }
  const hiddenLineCount = lines.length - shownLines.length;
  if (hiddenLineCount > 0) shownLines.push(`[cut: ${hiddenLineCount} more lines]`);
  const section = `${heading}${shownLines.join("\n")}\n`;
  remainingCharacters -= section.length;
  process.stdout.write(section);
}

function runCommand(repoRoot: string, command: string, commandArguments: string[]): Command {
  const finished = spawnSync(command, commandArguments, {
    cwd: repoRoot,
    encoding: "utf8",
    timeout: COMMAND_TIMEOUT_MS,
    maxBuffer: MAX_CAPTURED_BYTES,
    env: { ...process.env, GIT_TERMINAL_PROMPT: "0" },
  });
  return {
    title: [path.basename(command), ...commandArguments].join(" "),
    stdout: finished.stdout ?? "",
    stderr: finished.stderr ?? "",
    failure: finished.status === 0 ? "" : (finished.error?.message ?? `exit ${finished.status}`),
  };
}

function printCommand({ title, stdout, stderr, failure }: Command, maxCharacters?: number): void {
  const errorTail = failure ? stderr.trimEnd().split("\n").slice(-15).join("\n") : "";
  printSection({ title, text: [errorTail, stdout].filter(Boolean).join("\n"), failure, maxCharacters });
}

function printFile(rootDirectory: string, relativePath: unknown, maxCharacters?: number, maxLineCharacters?: number): void {
  const title = typeof relativePath === "string" ? relativePath : JSON.stringify(relativePath);
  if (typeof relativePath !== "string") return printSection({ title, text: "", failure: "not a path" });
  try {
    const realRoot = fs.realpathSync(rootDirectory);
    const realPath = fs.realpathSync(path.resolve(realRoot, relativePath));
    if (!realPath.startsWith(realRoot + path.sep)) return printSection({ title, text: "", failure: "outside the repo" });
    printSection({ title, text: fs.readFileSync(realPath, "utf8"), maxCharacters, maxLineCharacters });
  } catch (readError) {
    printSection({ title, text: "", failure: (readError as Error).message });
  }
}

function readProfile(repoRoot: string): Partial<ReleaseProfile> {
  const profilePath = path.join(repoRoot, ".claude", "release-profile.json");
  if (!fs.existsSync(profilePath)) {
    printSection({ title: "no release profile", text: "Derive it with the two files below." });
    printFile(import.meta.dirname, "subskills/derive-profile.md", 4000, 4000);
    printFile(import.meta.dirname, "references/profile-schema.md", 4000, 4000);
    return {};
  }
  printFile(repoRoot, ".claude/release-profile.json", 8000);
  try {
    return JSON.parse(fs.readFileSync(profilePath, "utf8")) ?? {};
  } catch (parseError) {
    printSection({ title: "profile", text: "", failure: (parseError as Error).message });
    return {};
  }
}

function printHistory(repoRoot: string, tagFormat: unknown): void {
  const mergedTags = runCommand(repoRoot, "git", ["for-each-ref", "--merged=HEAD", "--sort=-creatordate", "--format=%(refname:strip=2)", "refs/tags"]).stdout.split("\n").filter(Boolean);
  const releaseTagPattern = typeof tagFormat === "string" ? tagFormatPattern(tagFormat) : /(?:)/;
  const releaseTags = mergedTags.filter((tag) => releaseTagPattern.test(tag));
  const latestTag = releaseTags[0] ?? mergedTags[0];
  if (releaseTags.length === 0 && latestTag) {
    printSection({ title: "latest release tag", text: `newest merged tag is ${latestTag}`, failure: "no merged tag matches tag_format" });
  }
  printCommand(runCommand(repoRoot, "git", ["tag", "--sort=-creatordate"]), 400);
  printCommand(runCommand(repoRoot, "git", ["log", "--oneline", "--decorate", "--max-count=15"]));
  if (!latestTag) return;
  const unreleasedRange = `refs/tags/${latestTag}..HEAD`;
  printCommand(runCommand(repoRoot, "git", ["log", "--format=%h %s", unreleasedRange]), 3000);
  printCommand(runCommand(repoRoot, "git", ["diff", "--stat=120", unreleasedRange]), 3000);
}

function printContinuousIntegration(repoRoot: string, profileBranches: string[]): void {
  const tipRefs = ["HEAD", ...profileBranches.map((branch) => `refs/remotes/origin/${branch}`)];
  const tips = tipRefs.map((ref) => runCommand(repoRoot, "git", ["rev-parse", "--verify", "--quiet", ref]).stdout.trim());
  for (const tip of new Set(tips.filter(Boolean))) {
    const listing = runCommand(repoRoot, "gh", ["run", "list", "--commit", tip, "--limit", String(MAX_LISTED_RUNS), "--json", RUN_FIELDS]);
    printCommand({ ...listing, stdout: listing.stdout.replaceAll("},{", "},\n{") }, 5000);
    if ((listing.stdout.match(/"workflowName"/g) ?? []).length >= MAX_LISTED_RUNS) printSection({ title: "CI", text: `[cut: more than ${MAX_LISTED_RUNS} runs on ${tip}]` });
  }
}

function main(): void {
  const topLevel = runCommand(process.cwd(), "git", ["rev-parse", "--show-toplevel"]);
  if (topLevel.failure) {
    printCommand(topLevel);
    process.exit(1);
  }
  const repoRoot = topLevel.stdout.trim();
  const profile = readProfile(repoRoot);
  printCommand(runCommand(repoRoot, "git", ["fetch", "--tags", "origin"]), 1000);
  const landingPolicy = runCommand(repoRoot, process.execPath, [path.join(import.meta.dirname, "../landing/stamp.ts"), "verify"]);
  printSection({ title: "landing policy (no stamp is expected yet)", text: `${landingPolicy.stdout}${landingPolicy.stderr}` });
  printCommand(runCommand(repoRoot, "git", ["status", "--short", "--branch"]));
  printCommand(runCommand(repoRoot, "git", ["branch", "--all", "--verbose", "--verbose"]));
  const profileBranches = [profile.git?.integration, profile.git?.release_from].filter((branch) => typeof branch === "string");
  printContinuousIntegration(repoRoot, profileBranches);
  for (const profileFile of [profile.versioning?.version_file, profile.changelog?.path]) {
    if (profileFile !== undefined) printFile(repoRoot, profileFile);
  }
  printHistory(repoRoot, profile.versioning?.tag_format);
  const workflowFiles = runCommand(repoRoot, "git", ["ls-files", ".github/workflows"]).stdout.split("\n").filter(Boolean);
  for (const workflowFile of workflowFiles) printFile(repoRoot, workflowFile);
}

main();
