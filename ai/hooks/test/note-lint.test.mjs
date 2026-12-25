import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { after, test } from "node:test";
import { lintFindings } from "../lint-engines.mjs";
import { npmGlobalRoots } from "../validate-file.mjs";
import { makeOwnedRepository, runHook } from "./harness.mjs";

const ownedRepository = makeOwnedRepository("note-lint-");
const savePath = path.join(ownedRepository, "save.ts");
const committedCode = "async function load(): Promise<void> {}\nload();\n";
fs.writeFileSync(path.join(ownedRepository, "tsconfig.json"), JSON.stringify({ compilerOptions: { strict: true, module: "nodenext" } }));
fs.writeFileSync(savePath, committedCode);
spawnSync("git", ["-C", ownedRepository, "add", "-A"]);
spawnSync("git", ["-C", ownedRepository, "-c", "user.name=Carbon", "-c", "user.email=carbon@example.com", "-c", "commit.gpgsign=false", "commit", "-qm", "start"]);
fs.appendFileSync(savePath, "void load();\n");
after(() => fs.rmSync(ownedRepository, { recursive: true, force: true }));

const claudeEdit = { hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: savePath }, cwd: ownedRepository };

function noteAfter(payload, hookArguments, environment) {
  const hookProcess = runHook("note-lint.mjs", payload, environment, ownedRepository, hookArguments);
  assert.equal(hookProcess.status, 0, hookProcess.stderr);
  return hookProcess.stdout ? JSON.parse(hookProcess.stdout) : null;
}

test("each agent sees the lint problems on the lines it changed, and only those", () => {
  const codexPatch = { ...claudeEdit, tool_name: "apply_patch", tool_input: { command: "*** Begin Patch\n*** Update File: save.ts\n@@\n+void load();\n*** End Patch" } };
  for (const [payload, hookArguments] of [[claudeEdit, []], [codexPatch, ["--agent=codex"]]]) {
    const { hookEventName, additionalContext } = noteAfter(payload, hookArguments).hookSpecificOutput;
    assert.equal(hookEventName, "PostToolUse");
    assert.match(additionalContext, /the edit is saved:\n {2}save\.ts:3 typescript\(no-floating-promises\)[^\n]*\nThe review stamp refuses/);
  }
  const outsidePath = path.join(fs.mkdtempSync(`${ownedRepository}-outside-`), "x.ts");
  fs.writeFileSync(outsidePath, "export const limit = 1;\n");
  fs.writeFileSync(path.join(ownedRepository, "moved.ts"), fs.readFileSync(savePath));
  const movingPatch = { ...codexPatch, tool_input: { command: `*** Begin Patch\n*** Add File: ${outsidePath}\n+export const limit = 1;\n*** Update File: save.ts\n*** Move to: moved.ts\n@@\n+void load();\n*** End Patch` } };
  assert.deepEqual(noteAfter(movingPatch, ["--agent=codex"]).hookSpecificOutput.additionalContext.match(/moved\.ts:\d+/g), ["moved.ts:3"]);
  const agyEdit = { hookEventName: "PostToolUse", cwd: ownedRepository, result: "File updated.", error: "", toolCall: { name: "edit_file", args: { Path: savePath } } };
  assert.match(noteAfter(agyEdit, ["--agent=agy"]).overwriteResult, /^File updated\.\n\nLint notes[^]*save\.ts:3 /);
  assert.deepEqual(noteAfter({ ...agyEdit, result: undefined }, ["--agent=agy"]), {});
});

function recursionNotesIn(sourceByFileName) {
  return Object.entries(sourceByFileName).flatMap(([fileName, source]) => {
    const filePath = path.join(ownedRepository, fileName);
    fs.writeFileSync(filePath, source);
    return noteAfter({ ...claudeEdit, tool_input: { file_path: filePath } })?.hookSpecificOutput.additionalContext.match(/\S+:\d+ house\(no-recursion\) [^;,]+/g) ?? [];
  });
}

test("each way a function re-enters itself is noted in scripts, components, and Python", () => {
  const notes = recursionNotesIn({
    "walk.ts": [
      "export function walk(depth: number): number { return depth === 0 ? 0 : walk(depth - 1); }",
      "export class Walker { static step(depth: number): number { return depth === 0 ? 0 : Walker.step(depth - 1); } }",
      "export const cast = ((depth: number): number => (depth === 0 ? 0 : cast(depth - 1))) as (depth: number) => number;",
      "export function flat(node: { children: [] }): number[] { return node.children.flatMap(flat); }",
    ].join("\n"),
    "Tree.vue": "<template>\n  <p>one</p>\n</template>\n<script setup lang=\"ts\">\nfunction descend(depth: number): number { return depth === 0 ? 0 : descend(depth - 1); }\ndescend(1);\n</script>\n",
    "parity.py": "\ufeffdef is_even(count: int) -> bool:\n    return count == 0 or is_odd(count - 1)\n\n\ndef is_odd(count: int) -> bool:\n    return count != 0 and is_even(count - 1)\n",
  });
  assert.deepEqual(notes.map((note) => note.replace(" house(no-recursion)", "")), [
    "walk.ts:1 walk calls itself", "walk.ts:2 step calls itself", "walk.ts:3 cast calls itself", "walk.ts:4 flat calls itself",
    "Tree.vue:5 descend calls itself", "parity.py:2 is_even calls is_odd", "parity.py:6 is_odd calls is_even",
  ]);
});

test("delegation, a timer, a listener, and a shadowed name are not noted as recursion", () => {
  assert.deepEqual(recursionNotesIn({
    "delegate.ts": [
      "export class Store { close(): void {} api(): { close: () => void } { return { close: () => this.close() }; } }",
      "export class Job { static run(job: Job): void { console.log(job); } run(): void { Job.run(this); } }",
      "export function poll(): void { setTimeout(() => poll(), 1000); }",
      "export function onEnd(): void { document.removeEventListener(\"end\", onEnd); }",
      "export function save(api: { save: () => void }): void { const { save } = api; save(); }",
      "export function start(jobs: (() => void)[]): void { for (const start of jobs) start(); }",
    ].join("\n"),
    "launch.py": "def main() -> None:\n    from cli import main\n\n    main()\n",
  }), []);
});

test("the review stamp finds Rust functions that re-enter themselves, and passes delegation, a spawned task, and a shadowed name", () => {
  const sourceByFileName = {
    "walk.rs": [
      "impl<T> Deck<T> { fn count(&self) -> u8 { println!(\"{}\", self.count()); Deck::<u8>::count(self) } }",
      "fn flat(card: &Card) -> Vec<u8> { card.children.iter().flat_map(flat).collect() }",
      "fn first(depth: u8) { second(depth) }",
      "fn second(depth: u8) { let depths = vec![first(depth)]; }",
      "fn depth(card: &Card) -> u8 { let depth = depth(card); depth }",
      "#[cfg(unix)]\nfn climb(depth: u8) { crate::climb(depth) }\n#[cfg(windows)]\nfn climb(depth: u8) {}",
      "mod inner { fn check(card: &Card) -> Checked { card.children.iter().try_for_each(super::inner::check) } }",
      "trait Walk { fn walk(&self) { <Self as Walk>::walk(self) } }",
    ].join("\n"),
    "delegate.rs": [
      "impl Committer for Consumer { fn commit(&self) { Consumer::commit(self) } }",
      "struct Shelf;\nimpl Shelf { fn len(&self) -> u8 { 1 } }\nimpl Sized for Shelf { fn len(&self) -> u8 { self.len() } }",
      "impl Deck { fn close(&self) { self.inner.close() } }",
      "fn serve() { tokio::spawn(async move { serve().await }); }",
      "fn start(start: fn(u8)) { start(1) }",
      "impl From<&str> for Name { fn from(text: &str) -> Self { Self::from(text.to_string()) } }\nimpl From<String> for Name { fn from(text: String) -> Self { Name(text) } }",
      "impl Default for Crate<str> { fn default() -> Self { Crate::<[u8]>::default().into() } }\nimpl<T> Default for Crate<[T]> { fn default() -> Self { make() } }",
      "fn now() -> f64 { extern \"C\" { fn now() -> f64; } unsafe { now() } }",
    ].join("\n"),
  };
  for (const [fileName, source] of Object.entries(sourceByFileName)) fs.writeFileSync(path.join(ownedRepository, fileName), source);
  const { findings } = lintFindings({ root: ownedRepository, files: Object.keys(sourceByFileName), isTypeAware: false, timeoutMs: 20_000 });
  assert.deepEqual(findings.map(({ path: filePath, line, message }) => `${filePath}:${line} ${message.split(/[;,]/)[0]}`), [
    "walk.rs:1 count calls itself", "walk.rs:1 count calls itself", "walk.rs:2 flat calls itself", "walk.rs:3 first calls second", "walk.rs:4 second calls first",
    "walk.rs:5 depth calls itself", "walk.rs:7 climb calls itself", "walk.rs:10 check calls itself", "walk.rs:11 walk calls itself",
  ]);
});

test("a Rust grammar that does not load is reported under its own engine, and script recursion still counts", () => {
  const firstSearchedFolder = path.join(ownedRepository, "broken-grammar");
  const scopePath = path.join(firstSearchedFolder, "installs", "npm-ast-grep", "latest", "lib", "node_modules", "@ast-grep");
  const installedParser = npmGlobalRoots().map((globalRoot) => path.join(globalRoot, "@ast-grep", "napi")).find((candidate) => fs.existsSync(candidate));
  fs.mkdirSync(path.join(scopePath, "lang-rust"), { recursive: true });
  fs.symlinkSync(fs.realpathSync(installedParser), path.join(scopePath, "napi"));
  fs.writeFileSync(path.join(scopePath, "lang-rust", "index.js"), "throw new Error('No parser found');\n");
  fs.writeFileSync(path.join(ownedRepository, "again.js"), "function again() { return again(); }\n");
  fs.writeFileSync(path.join(ownedRepository, "again.rs"), "fn again() { again() }\n");
  const lintScript = `import { lintFindings } from ${JSON.stringify(path.join(import.meta.dirname, "..", "lint-engines.mjs"))};
    process.stdout.write(JSON.stringify(lintFindings({ root: process.cwd(), files: ["again.js", "again.rs"], isTypeAware: false, timeoutMs: 20000 })));`;
  const lintProcess = spawnSync(process.execPath, ["--input-type=module", "-e", lintScript], { cwd: ownedRepository, encoding: "utf8", env: { ...process.env, MISE_DATA_DIR: firstSearchedFolder } });
  const { findings, unjudged } = JSON.parse(lintProcess.stdout);
  assert.deepEqual(findings.filter(({ rule }) => rule === "house(no-recursion)").map(({ path: filePath }) => filePath), ["again.js"]);
  assert.deepEqual(unjudged.filter(({ explanation }) => explanation.includes("No parser found")).map(({ engine }) => engine), ["Rust recursion scan"]);
});

test("a file the recursion scan cannot read, or a parser that cannot load, leaves the other findings standing", () => {
  fs.writeFileSync(path.join(ownedRepository, "generated.py"), "def noop() -> None:\n    pass\n".repeat(2001));
  fs.writeFileSync(path.join(ownedRepository, "again.py"), "def again() -> None:\n    again()\n");
  const { findings, unjudged } = lintFindings({ root: ownedRepository, files: ["generated.py", "again.py"], isTypeAware: false, timeoutMs: 20_000 });
  assert.deepEqual(findings.filter(({ rule }) => rule === "house(no-recursion)").map(({ path: filePath }) => filePath), ["again.py"]);
  assert.deepEqual(unjudged.map(({ explanation }) => explanation), ["generated.py: more than 2000 functions"]);

  const brokenPrefix = path.join(ownedRepository, "broken-prefix");
  const brokenParser = path.join(brokenPrefix, "lib", "node_modules", "@ast-grep", "napi");
  fs.mkdirSync(brokenParser, { recursive: true });
  fs.writeFileSync(path.join(brokenParser, "index.js"), "throw new Error('Cannot find native binding');\n");
  assert.match(noteAfter(claudeEdit, [], { npm_config_prefix: brokenPrefix }).hookSpecificOutput.additionalContext, /save\.ts:3 typescript\(no-floating-promises\)/);
});

test("a repo the carbon unit does not own gets the same note, and a clean edit gets none", () => {
  const emptyListPath = path.join(ownedRepository, "no-owned-repos.txt");
  fs.writeFileSync(emptyListPath, "");
  assert.match(noteAfter(claudeEdit, [], { DOTFILES_OWNED_REPOS_FILE: emptyListPath }).hookSpecificOutput.additionalContext, /The review stamp refuses/);
  const cleanPath = path.join(ownedRepository, "clean.ts");
  fs.writeFileSync(cleanPath, "export const limit = 1;\n");
  assert.equal(noteAfter({ ...claudeEdit, tool_input: { file_path: cleanPath } }), null);
});
