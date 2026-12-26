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
  assert.match(circular.stderr, /1 net-new house\(no-import-circle\)\n {2}app\/deck\.ts:1 app\/\(shop\)\/card\.ts and app\/deck\.ts and app\/shop\.ts import each other/);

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
  assert.match(addedInPlace.stderr, /1 net-new clippy::unwrap_used\n  src\/lib\.rs:7 /);
  assert.equal(fs.readFileSync(path.join(owned, "generated", "schema.txt"), "utf8"), "live");

  writeInto(owned, "src/deck.rs", "pub fn double(count: u8) -> u8 {\n    let count = count.checked_mul(2).unwrap();\n    count\n}\n");
  writeInto(owned, "src/lib.rs", `mod deck;\npub use deck::double;\n\n${oldCode}`);
  const refused = stamp(owned);
  assert.equal(refused.status, 32, refused.stderr);
  assert.match(refused.stderr, /1 net-new clippy::unwrap_used\n  src\/deck\.rs:2 /);
  assert.match(refused.stderr, /1 net-new clippy::shadow_reuse/);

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

const RECURSIVE_GO = "package decks\n\nfunc even(count int) bool { return odd(count - 1) }\nfunc odd(count int) bool { return even(count - 1) }\n\nfunc (tree *Tree[K]) visit(node *Node) {\n\tfor _, child := range node.children {\n\t\ttree.visit(child)\n\t}\n}\n\nfunc run(root *Node) {\n\tvar walk func(*Node)\n\twalk = func(node *Node) { walk(node.next) }\n\twalk(root)\n}\n";
const DELEGATING_GO = "package decks\n\nfunc (server *Server) Close() { server.inner.Close() }\nfunc (client *Client) poll() { go client.poll() }\nfunc open(dial func()) { open := dial; open() }\nfunc (client *Client) schedule() { client.cron.AddFunc(client.nextRun(), func() { client.schedule() }) }\nfunc (pool *Pool) Stop() {\n\tfor _, pool := range pool.members {\n\t\tpool.Stop()\n\t}\n}\n";
const RECURSIVE_DART = "int depth(Node node) => node.children.map((child) => depth(child)).fold(0, max);\n\nclass Tree {\n  void visit(Node node) { _enter(node); }\n  void _enter(Node node) { this.visit(node); }\n}\n";
const DELEGATING_DART = "class DeckState extends State<Deck> {\n  @override\n  void dispose() { controller.dispose(); super.dispose(); }\n  Future<void> _open() async {\n    await showDialog(builder: (_) => Button(onPressed: () { _open(); }));\n  }\n  Deck copyWith(int size) => Deck(size);\n  static _Page<T> _pageOf<T>(T value) => _Page<T>(value);\n  Future<void> _poll() async {\n    await _refresh();\n    _poll();\n  }\n}\n\nvoid close(Database database) {\n  final (open, close) = handlersOf(database);\n  open(database);\n  close(database);\n}\n";
const PASSED_ON_DART = "class Tree {\n  static int depth(Node node) => switch (node) { Leaf() => 1, Branch(:final left) => 1 + Tree.depth(left) };\n  void visit(Node node) { node.children.forEach(visit); }\n  String render(Node node) => '(${render(node.left)})';\n}\n";
const ENDLESS_RETRY = "export async function deliver(): Promise<void> {\n  let isSent = false;\n  while (!isSent) {\n    try {\n      await send();\n      isSent = true;\n    } catch (error) {\n      report(error);\n    }\n  }\n}\n";
const ENDLESS_PYTHON_RETRY = "from collections.abc import Callable\n\n\ndef deliver(send: Callable[[], None]) -> None:\n    is_sent = False\n    while not is_sent:\n        try:\n            send()\n            is_sent = True\n        except OSError as error:\n            print(error)\n";

test("a review stamp refuses recursion in Go and Dart, and passes delegation, callbacks, and new goroutines", () => {
  const foreign = makeCommittedRepository(false);
  writeInto(foreign, "server.go", DELEGATING_GO);
  writeInto(foreign, "deck_state.dart", DELEGATING_DART);
  writeInto(foreign, "tree.pb.go", RECURSIVE_GO);
  writeInto(foreign, "tree.g.dart", RECURSIVE_DART);
  const passed = stamp(foreign);
  assert.equal(passed.status, 0, passed.stderr);
  assert.deepEqual(JSON.parse(passed.stdout).preexistingFailures, []);

  writeInto(foreign, "tree.go", RECURSIVE_GO);
  writeInto(foreign, "tree.dart", RECURSIVE_DART);
  const refused = stamp(foreign);
  assert.equal(refused.status, 32, refused.stderr);
  for (const expectedText of ["tree.go:3 even calls odd", "tree.go:8 visit calls itself", "tree.go:14 walk calls itself", "tree.dart:1 depth calls itself", "7 net-new house(no-recursion)"]) {
    assert.ok(refused.stderr.includes(expectedText), `${expectedText} missing from ${refused.stderr}`);
  }

  const indirect = makeCommittedRepository(false);
  writeInto(indirect, "tree.dart", PASSED_ON_DART);
  assert.match(stamp(indirect).stderr, /3 net-new house\(no-recursion\).*tree\.dart:2 depth calls itself.*tree\.dart:3 visit calls itself.*tree\.dart:4 render calls itself/s);
});

test("a review stamp refuses a loop that only a successful try can end, and passes one with a cap or a way out", () => {
  const foreign = makeCommittedRepository(false);
  writeInto(foreign, "capped.ts", ENDLESS_RETRY.replace("(!isSent)", "(!isSent && attempts < 5)").replace("report(error);", "report(error);\n      attempts += 1;"));
  writeInto(foreign, "raising.ts", ENDLESS_RETRY.replace("report(error)", "if (attempts > 3) throw error"));
  writeInto(foreign, "capped_inside.ts", ENDLESS_RETRY.replace("await send();", "attempts += 1;\n      if (attempts > 5) return;\n      await send();"));
  writeInto(foreign, "commands.ts", ENDLESS_RETRY.replaceAll("isSent", "isOpen").replace("isOpen = false", "isOpen = true").replace("(!isOpen)", "(isOpen)").replace("await send();\n      isOpen = true;", "const command = await read();\n      if (command === \"quit\") isOpen = false;\n      await run(command);"));
  writeInto(foreign, "capped_inside.py", ENDLESS_PYTHON_RETRY.replace("is_sent = False\n", "is_sent = False\n    attempts = 0\n").replace("            send()\n", "            attempts += 1\n            if attempts > 5:\n                return\n            send()\n"));
  writeInto(foreign, "raising.py", ENDLESS_PYTHON_RETRY.replace("print(error)", "raise ConnectionError from error"));
  const passed = stamp(foreign);
  assert.equal(passed.status, 0, passed.stderr);

  writeInto(foreign, "deliver.ts", ENDLESS_RETRY);
  writeInto(foreign, "deliver.py", ENDLESS_PYTHON_RETRY);
  writeInto(foreign, "assigned_first.ts", ENDLESS_RETRY.replace("await send();\n      isSent = true;", "isSent = await send();\n      report(isSent);"));
  writeInto(foreign, "inner_break.py", ENDLESS_PYTHON_RETRY.replace("print(error)", "for attempt in range(3):\n                print(error, attempt)\n                break"));
  const refused = stamp(foreign);
  assert.equal(refused.status, 32, refused.stderr);
  for (const expectedText of ["house(no-uncapped-retry)", "deliver.ts:3", "deliver.py:6", "assigned_first.ts:3", "inner_break.py:6"]) assert.ok(refused.stderr.includes(expectedText), `${expectedText} missing from ${refused.stderr}`);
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
  assert.match(stamp(owned).stderr, /1 net-new SC2086/);
});
