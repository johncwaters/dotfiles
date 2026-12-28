#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const FOOTER = "<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>";
const VERDICTS = ["APPROVE", "APPROVE WITH NITS", "REQUEST CHANGES", "BLOCKED"];
const APPROVING_VERDICTS = VERDICTS.slice(0, 2);
const SEVERITIES = ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NIT"];
const DISPOSITIONS = ["ACTIONABLE", "NIT", "AMBIGUOUS"];
const DRAFT_LINTER = fileURLToPath(new URL("../../writing-in-voice/scripts/lint-draft.mjs", import.meta.url));
const LANE_ROUTER = fileURLToPath(new URL("../../reviewing-code/scripts/route-lanes.mjs", import.meta.url));
const MAX_PRINTED_DIFF_BYTES = 8000;

const run = (program, programArguments, cwd) => execFileSync(program, programArguments, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 1 << 28 }).trim();
const writeJson = (filePath, value) => fs.writeFileSync(filePath, `${JSON.stringify(value, null, 2)}\n`);

function ruleLanesLine(range, repoPath, changedPaths) {
  const routed = spawnSync(process.execPath, [LANE_ROUTER, "--review-cmd", `git diff ${range}`, "--repo", repoPath, "--", ...changedPaths.split("\n").filter(Boolean)], { encoding: "utf8", maxBuffer: 1 << 28 });
  return routed.status === 0 ? `ruleLanes: ${routed.stdout.trim()}` : "ruleLanes: none, the router failed here";
}

function printableDiff(range, repoPath) {
  const shown = spawnSync("git", ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-relative", range], { cwd: repoPath, encoding: "utf8", maxBuffer: MAX_PRINTED_DIFF_BYTES });
  return shown.status === 0 && !shown.error ? `diff:\n${shown.stdout}` : `diff: not printed, over ${MAX_PRINTED_DIFF_BYTES} bytes or unreadable`;
}

function resolvePullRequest(requested, repoPath) {
  const fields = "number,url,title,body,baseRefName,headRefOid,author,isDraft";
  const viewed = JSON.parse(run("gh", ["pr", "view", ...(requested ? [requested] : []), "--json", fields], repoPath));
  const { number, url, title, body, isDraft, baseRefName: base, headRefOid: headSha } = viewed;
  const headRef = `refs/remotes/pr/${number}`;
  const baseRef = `refs/remotes/origin/${base}`;
  run("git", ["fetch", "origin", `+refs/pull/${number}/head:${headRef}`, `+refs/heads/${base}:${baseRef}`], repoPath);
  if (run("git", ["rev-parse", headRef], repoPath) !== headSha) throw new Error(`origin's pull/${number}/head is not ${headSha}: the head just moved (rerun), or origin is not the repo of ${url}`);
  const baseSha = run("git", ["merge-base", baseRef, headSha], repoPath);
  const range = `${baseSha}..${headSha}`;
  const changedPaths = run("git", ["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", "--no-relative", range], repoPath);
  const diffTotals = run("git", ["diff", "--shortstat", "--find-renames", range], repoPath);
  const isOwn = run("gh", ["api", "user", "--jq", ".login"], repoPath) === viewed.author.login;
  const pullFile = path.join(fs.mkdtempSync(path.join(os.tmpdir(), `pr-${number}-`)), "pull.json");
  const pull = { number, url, title, body, author: viewed.author.login, isOwn, isDraft, base, baseSha, headSha, repoPath, pullFile };
  writeJson(pullFile, pull);
  console.log(`${JSON.stringify(pull, null, 2)}\n${diffTotals}\n${ruleLanesLine(range, repoPath, changedPaths)}\nchanged files:\n${changedPaths}\n${printableDiff(range, repoPath)}`);
}

function headerField(reviewText, name) {
  const value = reviewText.match(new RegExp(`^${name}: *(.+)$`, "m"))?.[1].trim();
  if (!value) throw new Error(`the REVIEW_FILE has no ${name} line`);
  return value;
}

function parseFinding(row) {
  const [fieldText, ...bodyParts] = row.split(" | body: ");
  const finding = Object.fromEntries(fieldText.replace(/^- /, "").split(" | ").map((field) => field.split(/: (.*)/s, 2)));
  const isAnchorReadable = finding.line === "general" || (/^[1-9]\d*$/.test(finding.line) && ["RIGHT", "LEFT", undefined].includes(finding.side));
  const isComplete = finding.file && finding.reviewer && bodyParts.length > 0 && SEVERITIES.includes(finding.severity) && DISPOSITIONS.includes(finding.disposition);
  if (!row.startsWith("- file: ") || !isAnchorReadable || !isComplete) throw new Error(`not a one-line STRUCTURED_FINDINGS row: ${row}`);
  return { ...finding, side: finding.side ?? "RIGHT", body: bodyParts.join(" | body: ") };
}

function assertCoversRange(summary, { baseSha, headSha }) {
  const reviewedRanges = [...summary.matchAll(/\b([0-9a-f]{7,40})\.{2,3}([0-9a-f]{7,40})\b/g)];
  const isCovered = reviewedRanges.length > 0 && reviewedRanges.every(([, base, head]) => baseSha.startsWith(base) && headSha.startsWith(head));
  if (!isCovered) throw new Error(`the OVERALL_SUMMARY does not give ${baseSha}..${headSha} as its only range: a review of another head cannot post here`);
}

function parseReview(reviewText, pull) {
  const verdict = headerField(reviewText, "VERDICT");
  if (!VERDICTS.includes(verdict)) throw new Error(`verdict ${verdict} is not a completed review: post nothing`);
  const [, block, summary] = reviewText.match(/^STRUCTURED_FINDINGS:[ \t]*\n([\s\S]*?)^OVERALL_SUMMARY:([\s\S]*)/m) ?? [];
  if (!block?.trim()) throw new Error("the REVIEW_FILE needs a STRUCTURED_FINDINGS block, (none) when empty, then OVERALL_SUMMARY");
  assertCoversRange(summary, pull);
  const rows = block.split("\n").map((line) => line.trim()).filter((line) => line && line !== "(none)");
  return { verdict, truncated: headerField(reviewText, "TRUNCATED"), findings: rows.map(parseFinding) };
}

function renamedPaths({ baseSha, headSha, repoPath }) {
  const fields = run("git", ["diff", "--name-status", "-z", "--find-renames", "--diff-filter=R", "--no-relative", `${baseSha}..${headSha}`], repoPath).split("\0");
  return Array.from({ length: Math.floor(fields.length / 3) }, (_, index) => ({ oldPath: fields[index * 3 + 1], newPath: fields[index * 3 + 2] }));
}

function anchorPathOf({ file, line, side }, { baseSha, headSha, repoPath }, renames) {
  if (line === "general") return null;
  const { oldPath, newPath } = renames.find((rename) => rename.newPath === file || (side === "LEFT" && rename.oldPath === file)) ?? { oldPath: file, newPath: file };
  const asGitHubDiffs = ["--no-ext-diff", "--no-textconv", "--no-color", "--find-renames", "--unified=3", "--inter-hunk-context=0", "--diff-algorithm=default"];
  const diff = run("git", ["diff", ...asGitHubDiffs, `${baseSha}..${headSha}`, "--", `:(top,literal)${oldPath}`, `:(top,literal)${newPath}`], repoPath);
  const hunkRanges = diff.split("\n").map((diffLine) => diffLine.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/)).filter(Boolean).map(([, leftStart, leftCount = 1, rightStart, rightCount = 1]) =>
    side === "LEFT" ? [Number(leftStart), Number(leftCount)] : [Number(rightStart), Number(rightCount)]);
  return hunkRanges.some(([start, count]) => Number(line) >= start && Number(line) < start + count) ? newPath : null;
}

function wordedFindings(findings, folder, isReworded) {
  return findings.map((finding, index) => {
    const wordingFile = path.join(folder, `finding-${index + 1}.md`);
    if (!isReworded || !fs.existsSync(wordingFile)) fs.writeFileSync(wordingFile, `${finding.body}\n`);
    const body = fs.readFileSync(wordingFile, "utf8").trim();
    if (!body) throw new Error(`${wordingFile} is empty: write the finding's wording there`);
    return { ...finding, wordingFile, body, isChanged: body !== finding.body.trim() };
  });
}

function reviewPayload({ verdict, truncated, findings }, pull, degraded) {
  const tagOf = ({ reviewer, severity }) => `**[${reviewer}] ${severity}**`;
  const renames = renamedPaths(pull);
  const anchored = findings.map((finding) => ({ ...finding, anchorPath: anchorPathOf(finding, pull, renames) }));
  const inline = anchored.filter((finding) => finding.anchorPath);
  const unanchored = anchored.filter((finding) => !finding.anchorPath);
  const locationOf = ({ file, line }) => (line === "general" ? "" : ` \`${file}:${line}\``);
  const bullets = unanchored.map((finding) => `- ${tagOf(finding)}${locationOf(finding)} ${finding.body.replaceAll("\n", "\n  ")}`);
  const closing = [inline.length > 0 && "See inline comments.", findings.length === 0 && "No findings."].filter(Boolean);
  const canApprove = APPROVING_VERDICTS.includes(verdict) && truncated === "none" && degraded === "none" && !pull.isOwn;
  const findingsMarker = `<!-- team-review findings: ${findings.length} -->`;
  return {
    event: canApprove ? "APPROVE" : "COMMENT",
    body: [`Verdict: ${verdict}`, ...bullets, ...closing, FOOTER, findingsMarker].join("\n\n"),
    commit_id: pull.headSha,
    comments: inline.map((finding) => ({ path: finding.anchorPath, line: Number(finding.line), side: finding.side, body: `${tagOf(finding)}\n\n${finding.body}\n\n${FOOTER}` })),
  };
}

const asksQuestion = ({ body }) => body.replace(/(`+)[\s\S]*?\1/g, "").includes("?");

const postCommand = (pull, endpoint, bodyFile) => `gh api repos/${new URL(pull.url).pathname.split("/").slice(1, 3).join("/")}/pulls/${pull.number}/${endpoint} --method POST --input '${bodyFile}' --jq .html_url`;

function draftReview(pullFile, reviewFile, { degraded, reworded }) {
  if (!degraded) throw new Error("--degraded takes the degraded lanes, or none: a degraded review cannot approve");
  const pull = JSON.parse(fs.readFileSync(pullFile, "utf8"));
  const folder = path.dirname(pullFile);
  const review = parseReview(fs.readFileSync(reviewFile, "utf8"), pull);
  const findings = wordedFindings(review.findings, folder, reworded);
  const payload = reviewPayload({ ...review, findings }, pull, degraded);
  const bodyFile = path.join(folder, "body.json");
  writeJson(bodyFile, payload);
  const rankOf = ({ disposition, severity }) => (disposition === "NIT" ? "NIT" : severity);
  const counts = SEVERITIES.map((rank) => `${findings.filter((finding) => rankOf(finding) === rank).length} ${rank}`);
  console.log(`${payload.event}, ${payload.comments.length} inline + ${findings.length - payload.comments.length} in review body. Findings: ${counts.join(", ")}`);
  const rewordedNumbers = findings.flatMap(({ isChanged }, index) => (isChanged ? [index + 1] : [])).join(", ") || "none";
  if (findings.length > 0) console.log(`Reworded findings: ${rewordedNumbers}. The rest keep their REVIEW_FILE wording.`);
  const lint = findings.length > 0 ? spawnSync(process.execPath, [DRAFT_LINTER, "--longform", ...findings.map((finding) => finding.wordingFile)], { encoding: "utf8" }) : { status: 0 };
  const unasked = findings.filter((finding) => finding.disposition === "AMBIGUOUS" && !asksQuestion(finding)).map(({ wordingFile }) => `${wordingFile}: AMBIGUOUS with no question mark outside code: ask the author which reading is meant, with both stated\n`);
  if (lint.status !== 0 || unasked.length > 0) throw new Error(`${lint.stdout ?? ""}${lint.stderr ?? ""}${unasked.join("")}Edit the finding files, then rerun with --reworded.`);
  console.log(`Post with:\n${postCommand(pull, "reviews", bodyFile)}`);
}

function splitReview(pullFile) {
  const pull = JSON.parse(fs.readFileSync(pullFile, "utf8"));
  const folder = path.dirname(pullFile);
  const { comments, ...review } = JSON.parse(fs.readFileSync(path.join(folder, "body.json"), "utf8"));
  const posts = comments.map((comment, index) => ({ endpoint: "comments", name: `comment-${index + 1}.json`, content: { ...comment, commit_id: review.commit_id } }));
  if (comments.length === 0 || /^- \*\*\[/m.test(review.body)) posts.push({ endpoint: "reviews", name: "review.json", content: review });
  for (const { endpoint, name, content } of posts) {
    writeJson(path.join(folder, name), content);
    console.log(postCommand(pull, endpoint, path.join(folder, name)));
  }
}

const { values, positionals } = parseArgs({ allowPositionals: true, options: { repo: { type: "string", default: "." }, degraded: { type: "string" }, reworded: { type: "boolean", default: false } } });
const [action, ...operands] = positionals;
const actions = {
  resolve: () => resolvePullRequest(operands[0], path.resolve(values.repo)),
  draft: () => draftReview(operands[0], operands[1], values),
  split: () => splitReview(operands[0]),
};
try {
  if (!Object.hasOwn(actions, action ?? "")) throw new Error("usage: pull-request.mjs resolve [<pr>] --repo <path> | draft <pullFile> <REVIEW_FILE> --degraded <lanes or none> [--reworded] | split <pullFile>");
  actions[action]();
} catch (error) {
  console.error(error.stderr?.trim() || error.message);
  process.exitCode = 1;
}
