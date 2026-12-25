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
  return spawnSync("node", [path.join(SKILL_DIR, "stamp.ts"), "write", "--gate", gate, "--paths", "."], {
    cwd: repository, encoding: "utf8", env: { ...process.env, REVIEW_GATES_DIR: path.join(repository, ".git", "gates") },
  });
}

const ELSE_BRANCH = ["if (x) { a(); }", "e" + "lse { b(); }"].join(" ");

test("a review stamp refuses a diff that grows a rule by any write route, in every repo", () => {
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
  assert.equal(foreignComment.status, 32, foreignComment.stderr);
  writeInto(foreign, "kept.ts", `${ELSE_BRANCH}\n`);
  assert.equal(stamp(foreign).status, 32);
});

function commitAll(repository) {
  runGit(repository, ["add", "-A"]);
  runGit(repository, ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "more"]);
}

function makeLintedRepository(isOwned) {
  const repository = makeCommittedRepository(isOwned);
  writeInto(repository, "tsconfig.json", JSON.stringify({ compilerOptions: { strict: true, module: "nodenext" } }));
  writeInto(repository, "save.ts", "export function save(): void {}\nasync function load(): Promise<void> {}\nload();\n");
  writeInto(repository, "caller.ts", "import { save } from \"./save.ts\";\nsave();\n");
  commitAll(repository);
  return repository;
}

test("a review stamp refuses lint problems the change adds, callers in untouched files included, and leaves old ones alone", () => {
  const owned = makeLintedRepository(true);
  writeInto(owned, "save.ts", "export function save(): void {}\nasync function load(): Promise<void> {}\nload();\nexport const limit = 3;\n");
  const unchangedCount = stamp(owned);
  assert.equal(unchangedCount.status, 0, unchangedCount.stderr);
  assert.deepEqual(JSON.parse(unchangedCount.stdout).preexistingFailures, []);

  writeInto(owned, "save.ts", "export async function save(): Promise<void> {}\nasync function load(): Promise<void> {}\nload();\n");
  const brokenCaller = stamp(owned);
  assert.equal(brokenCaller.status, 32, brokenCaller.stderr);
  assert.match(brokenCaller.stderr, /1 net-new typescript\(no-floating-promises\)\n {2}caller\.ts:2 /);

  runGit(owned, ["checkout", "-q", "save.ts"]);
  writeInto(owned, "job.py", "def run() -> None:\n    try:\n        print(1)\n    except Exception:\n        print(2)\n\n\ncount: int = \"one\"\n");
  const python = stamp(owned);
  assert.equal(python.status, 32, python.stderr);
  for (const expectedText of ["BLE001", "job.py:4", "ty(invalid-assignment)"]) assert.ok(python.stderr.includes(expectedText), python.stderr);
});

test("a review stamp refuses leaked any, rebound Python names, and risky shell, and judges no leak where types do not resolve", () => {
  const foreign = makeLintedRepository(false);
  writeInto(foreign, "unresolved.ts", "import { gone } from \"not-installed\";\nexport const lost = gone().map((row) => row.name);\n");
  writeInto(foreign, "library.sh", "source \"$LIBRARY/log.sh\"\necho \"$FROM_LIBRARY\"\n");
  writeInto(foreign, "handler.ts", "import type { Handler } from \"not-installed\";\nexport const handler: Handler = (event) => event.id;\n");
  writeInto(foreign, "rows.py", "SUFFIXES = [name.lower() for name in (\"A\", \"B\")]\n\n\ndef total(rows: list[int], name: str) -> int:\n    del name\n    first = rows[0]\n    return first + sum(row for row in rows)\n");
  const passed = stamp(foreign);
  assert.equal(passed.status, 0, passed.stderr);

  writeInto(foreign, "leak.ts", "const parsed = JSON.parse(\"{}\");\nexport const name: string = parsed.name;\nexport const first = [1][0]!;\n");
  writeInto(foreign, "remove.sh", "rm $1\n");
  writeInto(foreign, "climb.py", "limit = 3\n\n\ndef climb(count: int) -> int:\n    count = count + 1\n    limit = count\n    _ = [count for count in range(limit)]\n    return 1 if limit else 2 if count else 3\n");
  const refused = stamp(foreign);
  assert.equal(refused.status, 32, refused.stderr);
  for (const expectedText of ["no-unsafe-member-access)\n  leak.ts:2", "no-non-null-assertion)\n  leak.ts:3", "SC2086\n  remove.sh:1", "house(no-param-reassign)\n  climb.py:5", "house(no-shadow)\n  climb.py:6", "house(no-shadow)\n  climb.py:6 limit is already bound in an outer scope; rename one\n  climb.py:7 count", "house(no-nested-ternary)\n  climb.py:8"]) {
    assert.ok(refused.stderr.includes(expectedText), `${expectedText} missing from ${refused.stderr}`);
  }
});

test("a review stamp refuses lint problems in a repo the carbon unit does not own", () => {
  const foreign = makeLintedRepository(false);
  writeInto(foreign, "caller.ts", "async function send(): Promise<void> {}\nvoid send();\n");
  const refused = stamp(foreign);
  assert.equal(refused.status, 32, refused.stderr);
  assert.match(refused.stderr, /caller\.ts:2 /);
});

test("a repo cannot loosen, hide from, or replace the engines that judge its own change", () => {
  const owned = makeLintedRepository(true);
  writeInto(owned, "ruff.py", "print(\"[]\")\n");
  writeInto(owned, "job.py", "count: int = 1\n");
  commitAll(owned);
  writeInto(owned, "ruff.toml", "lint.ignore = [\"F401\"]\n");
  writeInto(owned, "ty.toml", "[rules]\nall = \"ignore\"\n");
  writeInto(owned, ".eslintignore", "caller.ts\n");
  writeInto(owned, "job.py", "import os\ncount: int = \"one\"\n");
  writeInto(owned, "caller.ts", "async function send(): Promise<void> {}\nsend();\n");
  const loosened = stamp(owned);
  assert.equal(loosened.status, 32, loosened.stderr);
  for (const expectedText of ["F401", "ty(invalid-assignment)", "caller.ts:2 "]) assert.ok(loosened.stderr.includes(expectedText), loosened.stderr);
});

test("a stamp records a tsconfig the type checker rejects, since its promise rules were skipped", () => {
  const owned = makeLintedRepository(true);
  writeInto(owned, "tsconfig.json", JSON.stringify({ compilerOptions: { module: "commonjs", moduleResolution: "node" } }));
  commitAll(owned);
  writeInto(owned, "caller.ts", "async function send(): Promise<void> {}\nsend();\n");
  const skipped = stamp(owned);
  assert.equal(skipped.status, 0, skipped.stderr);
  assert.match(JSON.parse(skipped.stdout).preexistingFailures.join("\n"), /lint gate did not judge: Oxlint: type-aware rules skipped, tsconfig\.json/);
});

test("a review stamp refuses a file or function that grows past its size limit and passes one that shrinks", () => {
  const functionOf = (lineCount) => `export function run(): void {\n${"  console.log(1);\n".repeat(lineCount - 2)}}\n`;
  const owned = makeLintedRepository(true);
  writeInto(owned, "run.ts", functionOf(80));
  writeInto(owned, "long.ts", "console.log(1);\n".repeat(600));
  commitAll(owned);
  writeInto(owned, "run.ts", functionOf(70));
  writeInto(owned, "long.ts", "console.log(1);\n".repeat(590));
  const shrunk = stamp(owned);
  assert.equal(shrunk.status, 0, shrunk.stderr);
  writeInto(owned, "run.ts", functionOf(81));
  writeInto(owned, "long.ts", "console.log(1);\n".repeat(601));
  const grown = stamp(owned);
  assert.equal(grown.status, 32, grown.stderr);
  assert.match(grown.stderr, /File-size guard \(long\.ts\)[^]*1 net-new eslint\(max-lines-per-function\)\n {2}run\.ts:1 .*81/);
});
