import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { afterEach, test } from "node:test";
import { SKILL_DIR } from "../../skills/landing/test/helpers.ts";
import { makeOwnedRepository, removeAll } from "./harness.mjs";

const createdPaths = [];

afterEach(() => {
  for (const createdPath of createdPaths.splice(0)) removeAll(createdPath);
});

function makeCommittedRepository(isOwned) {
  const repository = makeOwnedRepository("diff-growth-");
  createdPaths.push(repository, `${repository}-owned-repos.txt`);
  if (!isOwned) fs.writeFileSync(`${repository}-owned-repos.txt`, "");
  writeInto(repository, "kept.ts", "a();\n// one\n");
  runGit(repository, ["add", "-A"]);
  runGit(repository, ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base"]);
  return repository;
}

function runGit(repository, args) {
  assert.equal(spawnSync("git", ["-C", repository, ...args]).status, 0);
}

function writeInto(repository, relativePath, content) {
  fs.writeFileSync(path.join(repository, relativePath), content);
}

function stamp(repository, gate = "gating-reviews") {
  return spawnSync("node", [path.join(SKILL_DIR, "stamp.ts"), "write", "--gate", gate, "--paths", ".", "--suite", "true"], {
    cwd: repository, encoding: "utf8", env: { ...process.env, REVIEW_GATES_DIR: path.join(repository, ".git", "gates") },
  });
}

const ELSE_BRANCH = ["if (x) { a(); }", "e" + "lse { b(); }"].join(" ");

test("a review stamp refuses a diff that grows a rule by any write route and judges comments only in owned code", () => {
  const owned = makeCommittedRepository(true);
  writeInto(owned, "new file.ts", `${ELSE_BRANCH}\n// two\n`);
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  for (const expectedText of ["No-else guard (new file.ts)", "1 net-new", ELSE_BRANCH, "Fix: invert", "No-comments guard (new file.ts)"]) {
    assert.ok(refused.stderr.includes(expectedText), `${expectedText} missing from ${refused.stderr}`);
  }

  const releasing = stamp(owned, "releasing");
  assert.equal(releasing.status, 0, releasing.stderr);

  fs.rmSync(path.join(owned, "new file.ts"));
  writeInto(owned, "kept.ts", `${ELSE_BRANCH}\n// one\n`);
  runGit(owned, ["update-index", "--assume-unchanged", "kept.ts"]);
  assert.equal(stamp(owned).status, 32);
  runGit(owned, ["update-index", "--no-assume-unchanged", "kept.ts"]);
  writeInto(owned, "kept.ts", "a();\n// one\n");
  fs.renameSync(path.join(owned, "kept.ts"), path.join(owned, "moved.ts"));
  const moved = stamp(owned);
  assert.equal(moved.status, 0, moved.stderr);

  const foreign = makeCommittedRepository(false);
  writeInto(foreign, "kept.ts", "a();\n// one\n// two\n");
  const foreignComment = stamp(foreign);
  assert.equal(foreignComment.status, 0, foreignComment.stderr);
  writeInto(foreign, "kept.ts", `${ELSE_BRANCH}\n`);
  assert.equal(stamp(foreign).status, 32);
});
