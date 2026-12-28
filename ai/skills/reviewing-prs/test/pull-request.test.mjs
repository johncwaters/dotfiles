import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("../scripts/pull-request.mjs", import.meta.url));

function publishPullRequest(context) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "reviewing-prs-"));
  context.after(() => fs.rmSync(folder, { recursive: true, force: true }));
  const clone = path.join(folder, "clone");
  const git = (...gitArguments) => execFileSync("git", ["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false", ...gitArguments], { cwd: clone, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  execFileSync("git", ["init", "-q", "--bare", path.join(folder, "origin.git")]);
  execFileSync("git", ["init", "-q", "-b", "main", clone]);
  git("remote", "add", "origin", path.join(folder, "origin.git"));
  const commit = (fileName, text) => {
    fs.writeFileSync(path.join(clone, fileName), text);
    git("add", "-A");
    git("commit", "-qm", fileName);
    return git("rev-parse", "HEAD");
  };
  const longText = Array.from({ length: 40 }, (_, index) => `row ${index}\n`).join("");
  fs.writeFileSync(path.join(clone, "old.txt"), longText);
  const baseSha = commit("a.txt", "one\ntwo\n");
  git("switch", "-qc", "feature");
  git("mv", "old.txt", "new.txt");
  fs.writeFileSync(path.join(clone, "new.txt"), longText.replace("row 20\n", "changed\r@@ -1,40 +1,40 @@\n"));
  const headSha = commit("a.txt", "one\nthree\n");
  git("push", "-q", "origin", "HEAD:refs/pull/7/head");
  git("switch", "-q", "main");
  commit("later.txt", "landed after the fork\n");
  git("push", "-q", "origin", "main");
  const viewed = { number: 7, url: "https://github.com/o/r/pull/7", title: "t", body: "b", baseRefName: "main", headRefOid: headSha, author: { login: "author" }, isDraft: false };
  fs.writeFileSync(path.join(folder, "gh"), `#!/bin/sh\n[ "$1" = api ] && { echo "$VIEWER"; exit; }\ncat <<'X'\n${JSON.stringify(viewed)}\nX\n`, { mode: 0o755 });
  const runScript = (viewer, ...scriptArguments) => spawnSync(process.execPath, [SCRIPT, ...scriptArguments], { encoding: "utf8", env: { ...process.env, TMPDIR: folder, VIEWER: viewer, PATH: `${folder}:${process.env.PATH}` } });
  const resolve = (viewer) => {
    const resolved = runScript(viewer, "resolve", "7", "--repo", clone);
    assert.equal(resolved.status, 0, resolved.stderr);
    assert.match(resolved.stdout, /^ruleLanes: \{"lanes":\["code"\],[\s\S]*^diff:\n[\s\S]*^\+three$/m);
    return JSON.parse(resolved.stdout.split("\n2 files changed")[0]);
  };
  const draft = (pull, reviewText, degraded = "none") => {
    const reviewFile = path.join(folder, "review.txt");
    fs.writeFileSync(reviewFile, reviewText);
    const drafted = runScript("reviewer", "draft", pull.pullFile, reviewFile, "--degraded", degraded);
    return { ...drafted, payload: drafted.status === 0 ? JSON.parse(fs.readFileSync(path.join(path.dirname(pull.pullFile), "body.json"), "utf8")) : null };
  };
  return { baseSha, headSha, resolve, draft, runScript, runGit: git };
}

const reviewOf = (verdict, range, rows = ["(none)"], truncated = "none") => `VERDICT: ${verdict}\nTRUNCATED: ${truncated}\n\nSTRUCTURED_FINDINGS:\n${rows.join("\n")}\n\nOVERALL_SUMMARY:\nRange ${range}.\n`;
const rowOf = (line, side, file = "a.txt") => `- file: ${file} | line: ${line} | side: ${side} | severity: MEDIUM | reviewer: lane | disposition: ACTIONABLE | body: Line ${line} | is wrong.`;

test("only a complete passing review of somebody else's current head approves", (context) => {
  const { baseSha, headSha, resolve, draft } = publishPullRequest(context);
  const pull = resolve("reviewer");
  assert.deepEqual([pull.baseSha, pull.headSha], [baseSha, headSha]);
  const range = `${baseSha}..${headSha}`;
  const clean = draft(pull, reviewOf("APPROVE", range)).payload;
  assert.equal(clean.event, "APPROVE");
  const [verdictLine, closingLine, footer, findingsMarker] = clean.body.split("\n\n");
  assert.deepEqual({ verdictLine, closingLine, findingsMarker }, { verdictLine: "Verdict: APPROVE", closingLine: "No findings.", findingsMarker: "<!-- team-review findings: 0 -->" });
  assert.match(footer, /Not written by a human<\/sub>$/);
  assert.equal(draft(resolve("author"), reviewOf("APPROVE", range)).payload.event, "COMMENT");
  const degradedReview = draft(pull, reviewOf("APPROVE", range), "boundary").payload;
  assert.equal(degradedReview.event, "COMMENT");
  assert.match(degradedReview.body, /<!-- team-review findings: 0 -->$/);
  assert.equal(draft(pull, reviewOf("APPROVE", range, ["(none)"], "code")).payload.event, "COMMENT");
  assert.equal(draft(pull, reviewOf("REQUEST CHANGES", range)).payload.event, "COMMENT");
  assert.equal(draft(pull, reviewOf("FAILED", range)).status, 1);
  assert.equal(draft(pull, reviewOf("APPROVE", `${baseSha}..${baseSha}, 1 file: ${headSha}.md`)).status, 1);
  assert.equal(draft(pull, reviewOf("APPROVE", range, [rowOf(2, "RIGHT"), "a line that is no row"])).status, 1);
});

test("a finding keeps its side, and one the diff cannot anchor stays in the review body", (context) => {
  const { baseSha, headSha, resolve, draft, runScript } = publishPullRequest(context);
  const pull = resolve("reviewer");
  const range = `${baseSha}..${headSha}`;
  const { payload, stdout } = draft(pull, reviewOf("APPROVE WITH NITS", range, [rowOf(2, "LEFT"), rowOf(40, "RIGHT"), rowOf("general", "RIGHT").replace("ACTIONABLE", "NIT")]));
  assert.match(stdout, /2 MEDIUM, 0 LOW, 1 NIT/);
  assert.deepEqual(payload.comments.map(({ path: file, line, side }) => [file, line, side]), [["a.txt", 2, "LEFT"]]);
  assert.match(payload.comments[0].body, /^\*\*\[lane\] MEDIUM\*\*\n\nLine 2 \| is wrong\.\n\n<sub>/);
  assert.match(payload.body, /`a\.txt:40` Line 40 \| is wrong\.\n\n- .*Line general \| is wrong\.\n\nSee inline comments\./);
  assert.match(payload.body, /<!-- team-review findings: 3 -->$/);
  const folder = path.dirname(pull.pullFile);
  fs.rmSync(path.join(folder, "finding-1.md"));
  fs.writeFileSync(path.join(folder, "finding-2.md"), "Is this row meant to go?\n");
  const reworded = runScript("reviewer", "draft", pull.pullFile, path.join(folder, "..", "review.txt"), "--degraded", "none", "--reworded");
  assert.match(reworded.stdout, /^Reworded findings: 2\. /m);
  const rewordedPayload = JSON.parse(fs.readFileSync(path.join(folder, "body.json"), "utf8"));
  assert.equal(rewordedPayload.comments[0].body, payload.comments[0].body);
  assert.match(rewordedPayload.body, /`a\.txt:40` Is this row meant to go\?\n/);
  const commands = runScript("reviewer", "split", pull.pullFile).stdout.trim().split("\n");
  assert.deepEqual(commands.map((command) => command.match(/pulls\/7\/(\w+)/)[1]), ["comments", "reviews"]);
  const readingsOnly = draft(pull, reviewOf("APPROVE WITH NITS", range, [rowOf(2, "RIGHT").replace("ACTIONABLE", "AMBIGUOUS").replace("is wrong", "is meant, or `a?.b` is")]));
  assert.equal(readingsOnly.status, 1);
  assert.match(readingsOnly.stderr, /finding-1\.md: AMBIGUOUS with no question mark/);
});

test("a renamed file anchors as GitHub shows it, whatever the clone's diff settings", (context) => {
  const { baseSha, headSha, resolve, draft, runGit } = publishPullRequest(context);
  runGit("config", "diff.context", "40");
  const rows = [rowOf(21, "RIGHT", "new.txt"), rowOf(21, "LEFT", "old.txt"), rowOf(2, "RIGHT", "new.txt")];
  const { payload } = draft(resolve("reviewer"), reviewOf("APPROVE WITH NITS", `${baseSha}..${headSha}`, rows));
  assert.deepEqual(payload.comments.map(({ path: file, line, side }) => [file, line, side]), [["new.txt", 21, "RIGHT"], ["new.txt", 21, "LEFT"]]);
  assert.match(payload.body, /`new\.txt:2`/);
});
