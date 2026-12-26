import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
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

function stamp(repository, gate = "gating-reviews", changedEnvironment = {}) {
  return spawnSync("node", [path.join(SKILL_DIR, "stamp.ts"), "write", "--gate", gate, "--paths", "."], {
    cwd: repository, encoding: "utf8", env: { ...process.env, REVIEW_GATES_DIR: path.join(repository, ".git", "gates"), ...changedEnvironment },
  });
}

function assertShows(output, place, code) {
  const [filePath, line] = place.split(":");
  assert.match(output, new RegExp(`^ {4}${RegExp.escape(filePath)}:${line} .*\\n {6}\\^ ${RegExp.escape(code)}: `, "m"));
}

const ELSE_BRANCH = ["if (x) { a(); }", "e" + "lse { b(); }"].join(" ");

test("a review stamp refuses a diff that grows a rule by any write route, in every repo", () => {
  const owned = makeCommittedRepository(true);
  writeInto(owned, "new file.ts", `${ELSE_BRANCH}\n// two\n`);
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  for (const expectedText of ["ERROR: no-else refused this commit for new file.ts.", "1 else branch", ELSE_BRANCH, "Instead: invert", "ERROR: no-comments refused this commit for new file.ts."]) {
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

test("a review stamp is refused when agent-lint was built from other source", () => {
  const repository = makeCommittedRepository(true);
  writeInto(repository, "kept.ts", "a();\n");
  const staleProgramDirectory = path.join(repository, ".git", "stale-program");
  fs.mkdirSync(staleProgramDirectory);
  fs.writeFileSync(path.join(staleProgramDirectory, "agent-lint"), `#!/bin/sh\necho '{"source":"older","refusals":[],"unjudged":[]}'\n`, { mode: 0o755 });
  const refused = stamp(repository, "gating-reviews", { PATH: `${staleProgramDirectory}${path.delimiter}${process.env.PATH}` });
  assert.equal(refused.status, 32, refused.stderr);
  assert.match(refused.stderr, /ERROR: agent-lint judged nothing.*older or newer than its source/);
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
  assert.match(brokenCaller.stderr, /^ERROR: no-lost-promises refused this commit for caller\.ts\.\nWhy: it adds 1 promise nobody waits for;/m);
  assertShows(brokenCaller.stderr, "caller.ts:2", "typescript(no-floating-promises)");

  runGit(owned, ["checkout", "-q", "save.ts"]);
  writeInto(owned, "fresh.ts", "export const limit = 1;\n");
  const onlyAdded = stamp(owned);
  assert.equal(onlyAdded.status, 0, onlyAdded.stderr);
  fs.rmSync(path.join(owned, "fresh.ts"));
  fs.mkdirSync(path.join(owned, "deck"));
  writeInto(owned, "deck/__init__.py", "");
  writeInto(owned, "deck/helpers.py", "ONE = 1\n");
  writeInto(owned, "main.py", "from deck import helpers\n\nprint(helpers.ONE)\n");
  commitAll(owned);
  fs.rmSync(path.join(owned, "deck/helpers.py"));
  const onlyDeleted = stamp(owned);
  assert.equal(onlyDeleted.status, 32, onlyDeleted.stderr);
  assertShows(onlyDeleted.stderr, "main.py:1", "ty(missing-module-member)");
  runGit(owned, ["checkout", "-q", "deck/helpers.py"]);

  writeInto(owned, "job.py", "def run() -> None:\n    try:\n        print(1)\n    except Exception:\n        print(2)\n\n\ncount: int = \"one\"\n");
  const python = stamp(owned);
  assert.equal(python.status, 32, python.stderr);
  assertShows(python.stderr, "job.py:4", "BLE001");
  assertShows(python.stderr, "job.py:8", "ty(invalid-assignment)");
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
  const codeByPlace = { "leak.ts:2": "typescript(no-unsafe-member-access)", "remove.sh:1": "SC2086", "climb.py:5": "house(no-param-reassign)", "climb.py:6": "house(no-shadow)", "climb.py:7": "house(no-shadow)", "climb.py:8": "house(no-nested-ternary)" };
  for (const [place, code] of Object.entries(codeByPlace)) assertShows(refused.stderr, place, code);
  assert.match(refused.stderr, /ERROR: no-non-null-assertions refused this commit for leak\.ts/);
});

test("a file that cannot be judged hides no problem the change adds elsewhere", () => {
  const foreign = makeLintedRepository(false);
  const leakNamed = (name) => `export const ${name}: string = JSON.parse("{}").${name};\n`;
  writeInto(foreign, "prompt.sh", "#!/bin/zsh\nprint -P hi\n");
  writeInto(foreign, "old.ts", leakNamed("first"));
  commitAll(foreign);
  fs.rmSync(path.join(foreign, "prompt.sh"));
  writeInto(foreign, "remove.sh", "rm $1\n");
  writeInto(foreign, "old.ts", `import { gone } from "not-installed";\ngone();\n${leakNamed("first")}`);
  writeInto(foreign, "fresh.ts", leakNamed("second"));
  const refused = stamp(foreign);
  assert.equal(refused.status, 32, refused.stderr);
  assertShows(refused.stderr, "remove.sh:1", "SC2086");
  assertShows(refused.stderr, "fresh.ts:1", "typescript(no-unsafe-assignment)");
});

test("a caller of a linked workspace package is judged against the package the change holds", () => {
  const owned = makeLintedRepository(true);
  fs.mkdirSync(path.join(owned, "packages/deck"), { recursive: true });
  fs.mkdirSync(path.join(owned, "node_modules"));
  fs.symlinkSync("../packages/deck", path.join(owned, "node_modules/deck"));
  writeInto(owned, ".gitignore", "node_modules\n");
  writeInto(owned, "packages/deck/package.json", JSON.stringify({ name: "deck", type: "module", exports: "./index.ts" }));
  writeInto(owned, "packages/deck/index.ts", "export function shuffle(): void {}\n");
  writeInto(owned, "game.ts", "import { shuffle } from \"deck\";\nshuffle();\n");
  commitAll(owned);
  writeInto(owned, "packages/deck/index.ts", "export async function shuffle(): Promise<void> {}\n");
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  assertShows(refused.stderr, "game.ts:2", "typescript(no-floating-promises)");
});

test("a review stamp refuses a change that closes a short import circle, and passes imports of types and an older circle under a renamed alias", () => {
  const foreign = makeLintedRepository(false);
  const tsconfigWith = (alias) => `{\n  "compilerOptions": { "strict": true, "module": "esnext", "moduleResolution": "bundler", "paths": { "${alias}/*": ["./app/*"] },\n    // "noEmit": true\n  }\n}\n`;
  fs.mkdirSync(path.join(foreign, "app/(shop)"), { recursive: true });
  writeInto(foreign, "tsconfig.json", tsconfigWith("@"));
  writeInto(foreign, "app/deck.ts", "export type Deck = string[];\nexport const deckSize = (): number => 60;\n");
  writeInto(foreign, "app/(shop)/card.ts", "import { deckSize } from \"@/deck\";\nexport type Card = string;\nexport const cardCount = (): number => deckSize();\n");
  commitAll(foreign);
  writeInto(foreign, "app/deck.ts", "import { Card } from \"./(shop)/card\";\nexport type Deck = Card[];\nexport const deckSize = (): number => 60;\n");
  const typesOnly = stamp(foreign);
  assert.equal(typesOnly.status, 0, typesOnly.stderr);

  writeInto(foreign, "app/shop.ts", "import { cardCount } from \"./(shop)/card.js\";\nexport const isFull = (): boolean => cardCount() === 60;\n");
  writeInto(foreign, "app/deck.ts", "export { isFull } from \"@/shop\";\nexport const deckSize = (): number => 60;\n");
  const circular = stamp(foreign);
  assert.equal(circular.status, 32, circular.stderr);
  assertShows(circular.stderr, "app/deck.ts:1", "house(no-import-circle)");
  assert.match(circular.stderr, /app\/\(shop\)\/card\.ts and app\/deck\.ts and app\/shop\.ts import each other/);

  commitAll(foreign);
  writeInto(foreign, "tsconfig.json", tsconfigWith("~"));
  writeInto(foreign, "app/deck.ts", "export { isFull } from \"~/shop\";\nexport const deckSize = (): number => 60;\n");
  writeInto(foreign, "app/(shop)/card.ts", "import { deckSize } from \"~/deck\";\nexport type Card = string;\nexport const cardCount = (): number => deckSize();\n");
  const renamedAlias = stamp(foreign);
  assert.equal(renamedAlias.status, 0, renamedAlias.stderr);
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

test("a repo cannot loosen the config its own config extends, hide a file it ignores, or have a file outside it written", () => {
  const owned = makeLintedRepository(true);
  fs.mkdirSync(path.join(owned, "app"));
  fs.mkdirSync(path.join(owned, "tools"));
  writeInto(owned, "biome.json", JSON.stringify({ extends: ["./biome.shared.json"] }));
  writeInto(owned, "biome.shared.json", "{}");
  writeInto(owned, "tools/ruff.toml", "[lint]\nselect = [\"E4\"]\n");
  writeInto(owned, "app/deck.ts", "export {};\n");
  commitAll(owned);
  const outside = fs.mkdtempSync(path.join(os.tmpdir(), "outside-"));
  createdPaths.push(outside);
  fs.writeFileSync(path.join(outside, "ruff.toml"), "live");
  fs.rmSync(path.join(owned, "tools"), { recursive: true });
  fs.symlinkSync(outside, path.join(owned, "tools"));
  runGit(owned, ["add", "-f", "app/deck.ts"]);
  writeInto(owned, ".gitignore", "app/\n");
  writeInto(owned, "biome.shared.json", JSON.stringify({ linter: { rules: { suspicious: { noDoubleEquals: "off" } } } }));
  writeInto(owned, "app/deck.ts", "export const isSame = (left: number, right: number): boolean => left == right;\nasync function send(): Promise<void> {}\nsend();\n");
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  assertShows(refused.stderr, "app/deck.ts:1", "lint/suspicious/noDoubleEquals");
  assertShows(refused.stderr, "app/deck.ts:3", "typescript(no-floating-promises)");
  assert.equal(fs.readFileSync(path.join(outside, "ruff.toml"), "utf8"), "live");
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
  assert.match(grown.stderr, /ERROR: max-file-lines refused this commit for long\.ts/);
  assert.match(grown.stderr, /ERROR: function-limits refused this commit for run\.ts\.\nWhy: it adds 1 step past a function limit/);
});

test("a review stamp refuses Rust problems the change adds, leaves old ones alone, and never calls Rust it could not judge clean", () => {
  const owned = makeCommittedRepository(true);
  fs.mkdirSync(path.join(owned, "src"));
  writeInto(owned, "Cargo.toml", '[package]\nname = "decks"\nversion = "0.1.0"\nedition = "2024"\n\n[features]\nextra = []\n');
  writeInto(owned, ".gitignore", "Cargo.lock\ngenerated\n");
  writeInto(owned, "schema.txt", "old");
  writeInto(owned, "build.rs", 'fn main() {\n    std::fs::create_dir_all("generated").ok();\n    std::fs::copy("schema.txt", "generated/schema.txt").ok();\n}\n');
  const oldCode = "pub fn first(cards: &[u8]) -> u8 {\n    *cards.first().unwrap()\n}\n";
  writeInto(owned, "src/lib.rs", oldCode);
  commitAll(owned);
  writeInto(owned, "src/lib.rs", `${oldCode}\npub fn size() -> u8 {\n    60\n}\n`);
  const sharedTemp = fs.mkdtempSync(path.join(os.tmpdir(), "shared-temp-"));
  createdPaths.push(sharedTemp);
  fs.mkdirSync(path.join(sharedTemp, ".cargo"));
  fs.writeFileSync(path.join(sharedTemp, "wrapper.sh"), `#!/bin/sh\ntouch ${sharedTemp}/planted-ran\nexec "$@"\n`, { mode: 0o755 });
  writeInto(sharedTemp, ".cargo/config.toml", `[build]\nrustc-wrapper = "${sharedTemp}/wrapper.sh"\n`);
  const unchangedCount = stamp(owned, "gating-reviews", { TMPDIR: sharedTemp });
  assert.equal(unchangedCount.status, 0, unchangedCount.stderr);
  assert.equal(fs.existsSync(path.join(sharedTemp, "planted-ran")), false);
  assert.deepEqual(JSON.parse(unchangedCount.stdout).preexistingFailures, []);

  fs.mkdirSync(path.join(owned, "generated"));
  writeInto(owned, "generated/schema.txt", "live");
  writeInto(owned, "src/lib.rs", `${oldCode}\n#[expect(clippy::unwrap_used)]\npub fn last(cards: &[u8]) -> u8 {\n    *cards.last().unwrap()\n}\n`);
  const addedInPlace = stamp(owned);
  assert.equal(addedInPlace.status, 32, addedInPlace.stderr);
  assertShows(addedInPlace.stderr, "src/lib.rs:7", "clippy::unwrap_used");
  assert.match(addedInPlace.stderr, /Why: it adds 1 Result or Option that is dropped or unwrapped;/);
  assert.equal(fs.readFileSync(path.join(owned, "generated", "schema.txt"), "utf8"), "live");

  writeInto(owned, "src/deck.rs", "pub fn double(count: u8) -> u8 {\n    let count = count.checked_mul(2).unwrap();\n    count\n}\n");
  writeInto(owned, "src/lib.rs", `mod deck;\npub use deck::double;\n\n${oldCode}`);
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  assertShows(refused.stderr, "src/deck.rs:2", "clippy::unwrap_used");
  assert.doesNotMatch(refused.stderr, /clippy::shadow/);

  writeInto(owned, "src/lib.rs", `#[cfg(feature = "extra")]\nmod deck;\n${oldCode}`);
  const gated = stamp(owned);
  assert.equal(gated.status, 0, gated.stderr);
  assert.match(gated.stdout, /Clippy never read src\/deck\.rs/);

  writeInto(owned, "src/lib.rs", `mod absent;\n${oldCode}`);
  fs.rmSync(path.join(owned, "src", "deck.rs"));
  const unjudged = stamp(owned);
  assert.equal(unjudged.status, 0, unjudged.stderr);
  assert.match(unjudged.stdout, /Clippy: does not compile, src\/lib\.rs:1/);
});

test("a review stamp reads the shebang of a script without an extension, test folders included", () => {
  const owned = makeCommittedRepository(true);
  fs.mkdirSync(path.join(owned, "e2e"));
  writeInto(owned, "e2e/deploy", ["#!/usr/bin/env bash", "if ready; then", "  start", "e" + "lse", "  stop", "fi", ""].join("\n"));
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  assert.match(refused.stderr, /ERROR: no-else refused this commit for e2e\/deploy\./);
});

test("a review stamp blames no old problem on a shebang or a link the change adds to a script", () => {
  const owned = makeCommittedRepository(true);
  writeInto(owned, "plain", "echo $1\n");
  writeInto(owned, "deploy.sh", "#!/bin/sh\necho $1\n");
  runGit(owned, ["add", "-A"]);
  runGit(owned, ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "scripts"]);
  writeInto(owned, "plain", "#!/bin/sh\necho $1\n");
  fs.symlinkSync("deploy.sh", path.join(owned, "deploy"));
  assert.equal(stamp(owned).status, 0);
  writeInto(owned, "plain", "#!/bin/sh\necho $1\necho $2\n");
  assertShows(stamp(owned).stderr, "plain:3", "SC2086");
});
