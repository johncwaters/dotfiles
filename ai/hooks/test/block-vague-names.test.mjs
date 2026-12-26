import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { makeOwnedRepository, runGrowthRule } from "./harness.mjs";

const ownedRepository = makeOwnedRepository("block-vague-names-owned-");
const NAMING_RULES = ["no-vague-names", "booleans-assert", "durations-name-their-unit"];

function decisionOf(rule, filePath, content) {
  const hookProcess = runGrowthRule(`ERROR: ${rule}`, { tool_name: "Write", tool_input: { file_path: filePath, content } });
  assert.equal(hookProcess.status, 0);
  if (!hookProcess.stdout) return "allow";
  return JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecision;
}

function refusingRulesOf(fileName, content) {
  return NAMING_RULES.filter((rule) => decisionOf(rule, path.join(ownedRepository, fileName), content) === "deny");
}

test("vague and single-letter bindings in an owned repo are denied in JavaScript, TypeScript, Python and Rust", () => {
  const vagueWrites = [
    ["load.ts", "const data = fetchInvoices();"],
    ["load.js", "function parse(tmp, count) { return count; }"],
    ["load.ts", "invoices.map((x) => x.total);"],
    ["load.js", "try { run(); } catch (e) { report(); }"],
    ["load.ts", "for (let k = 0; k < rows.length; k++) {}"],
    ["load.test.ts", "invoices.map((t) => t.total);"],
    ["load.test.ts", "test(\"loads\", (t, x) => t.plan(1));"],
    ["load.test.ts", "test(\"loads\", async (t) => { rows.map((x) => x.total); });"],
    ["load.test.ts", "test(\"loads\", [first, t => t.total]);"],
    ["load.test.ts", "test(\"loads\", () => { const pair = [1, t => t.total]; });"],
    ["load.test.ts", "latest(\"loads\", (t) => t.plan(1));"],
    ["load.py", "result = fetch_invoices()"],
    ["load.py", "def parse(self, res):\n    return res"],
    ["load.py", "for x in invoices:\n    print(x)"],
    ["load.ts", "export function loadInvoices(\n  data: string,\n  count: number,\n) {}"],
    ["load.py", "def load_invoices(\n    tmp,\n):\n    pass"],
    ["load.ts", "const unpaidInvoices = 1, data = 2;"],
    ["load.py", "try:\n    run()\nexcept ValueError as e:\n    pass"],
    ["load.py", "with open(path) as f:\n    pass"],
    ["load.py", "if (data := fetch()):\n    pass"],
    ["load.rs", "fn load() { let data = fetch(); }"],
    ["load.rs", "fn load(rows: &[Row]) { rows.iter().map(|x| x.total); }"],
    ["load.rs", "fn load() { match row { Ok(row) => 1, Err(e) => 2 }; }"],
    ["load.vue", "<script setup lang=\"ts\">\nconst data = fetchInvoices();\n</script>"],
    ["load.ts", "class Deck {\n  data = 1;\n}"],
    ["load.tsx", "export type Cards = import('./deck').Deck<string>;\nconst data = fetchInvoices();"],
  ];
  for (const [fileName, content] of vagueWrites) assert.equal(refusingRulesOf(fileName, content).includes("no-vague-names"), true, content);
});

test("domain names, loop counters, destructuring, strings and keyword arguments pass", () => {
  const namedWrites = [
    ["load.ts", "const unpaidInvoices = fetchInvoices();"],
    ["load.ts", "for (let i = 0; i < rows.length; i++) { for (let j = 0; j < i; j++) {} }"],
    ["load.ts", "const { data } = await client.get(url);"],
    ["load.ts", "const render = ({ data }: Props) => data.title;"],
    ["load.ts", "const label = \"const data = 1\";"],
    ["load.ts", "if (isReady) { start(); }"],
    ["load.test.ts", "test(\"loads\", { timeout: limit() }, async (t) => { await t.test(\"part\", t => t.plan(1)); });"],
    ["load.test.ts", "test('loads', (t: TestContext) => t.plan(1));"],
    ["load.py", "for i in range(rows):\n    send(payload=rows[i], data=None)"],
    ["load.py", "response = requests.post(\n    invoice_url,\n    data=encoded_invoice,\n)"],
    ["load.md", "const data = 1;"],
    ["load.rs", "impl Load for Deck { fn load(&self, is_ready: bool, timeout_ms: u64) { for i in 0..3 { self.data.push(\"let data = 1\"); } } }"],
    ["load.rs", "fn load() { let mask = !(alignment - 1); let mut checksum = !0u32; }"],
    ["load.rs", "fn load() { match color { Color::Red => 1, Card { name, .. } => 2 }; }"],
    ["load.ts", "class Deck {\n  cards = 1;\n}"],
    ["load.vue", "<script>\nexport default { data() { return { cards: [] }; } };\n</script>"],
  ];
  for (const [fileName, content] of namedWrites) assert.deepEqual(refusingRulesOf(fileName, content), [], content);
});

test("a vague name kept by an edit passes, and one added in a repo the carbon unit does not own is denied", () => {
  const keptName = runGrowthRule("ERROR: no-vague-names", {
    tool_name: "Edit",
    tool_input: { file_path: path.join(ownedRepository, "missing.ts"), old_string: "const data = load(a);", new_string: "const data = load(b);" },
  });
  assert.equal(keptName.stdout, "");
  const foreignRepository = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "block-vague-names-foreign-")));
  assert.equal(decisionOf("no-vague-names", path.join(foreignRepository, "load.ts"), "const data = load();"), "deny");
});

test("an agy write adding a vague name to an owned repo is denied in agy's reply shape", () => {
  const agyWrite = runGrowthRule("ERROR: no-vague-names", {
    hookEventName: "PreToolUse",
    conversationId: "agy-conversation",
    toolCall: { name: "write_file", args: { Path: path.join(ownedRepository, "load.ts"), Content: "const tmp = 1;" } },
  }, {}, process.cwd(), ["--agent=agy"]);
  assert.equal(JSON.parse(agyWrite.stdout).decision, "deny");
});

test("shortened words, booleans that assert nothing, and durations without a unit are denied", () => {
  const unclearWrites = [
    ["load.ts", "const prevEntry = entries.at(-1);", ["no-vague-names"]],
    ["load.ts", "try { run(); } catch (err) { report(err); }", ["no-vague-names"]],
    ["load.ts", "let settled = false;", ["booleans-assert"]],
    ["load.ts", "function loadInvoices(strict: boolean) {}", ["booleans-assert"]],
    ["load.ts", "const sameOwner = invoice.owner === account.id;", ["booleans-assert"]],
    ["load.js", "const timeout = 5000;", ["durations-name-their-unit"]],
    ["load.ts", "const sameStatus = order.status === \"paid\" && !order.lateAt;", ["booleans-assert"]],
    ["load.py", "def load_invoices(retry_delay: int = 5):\n    pass", ["durations-name-their-unit"]],
    ["load.py", "def load_invoices(strict: bool = False):\n    pass", ["booleans-assert"]],
    ["load.rs", "fn load(ready: bool, timeout: u64) {}", ["booleans-assert", "durations-name-their-unit"]],
    ["load.rs", "fn load() { let timeout = 30_u64; }", ["durations-name-their-unit"]],
    ["load.rs", "fn load() { let ready = !(rows == 1 && cards == 2); }", ["booleans-assert"]],
  ];
  for (const [fileName, content, refusingRules] of unclearWrites) assert.deepEqual(refusingRulesOf(fileName, content), refusingRules, content);
});

test("asserting booleans, durations with units, and values that only contain a comparison pass", () => {
  const clearWrites = [
    ["load.ts", "let isSettled = false;\nconst hasOwner = invoice.owner !== null;\nconst timeoutMs = 5000;\nconst crossesPage = mark.end > page.end;"],
    ["load.ts", "const unpaidInvoices = invoices.filter((invoice) => invoice.paidAt === null);"],
    ["load.ts", "const label = isPaid === true ? paidLabel : dueLabel;"],
    ["load.ts", "const element = document.querySelector(selector);\nconst messageCount = messages.length;"],
    ["load.ts", "const headTrim = sound.skippedSeconds > 0\n  ? describeSkip(sound)\n  : describeStart(sound);"],
    ["load.ts", "const badge = createBadge(cards.length > 9, theme);"],
    ["load.test.ts", "test('splits', () => {\n  const chunks = splitBrief(brief)\n  assert.ok(chunks.length > 1, 'more than one')\n})"],
    ["load.tsx", "const banner = <p>Sign in to continue, it is free</p>;"],
    ["load.js", "const duePattern = /due in \\d+ days/;"],
    ["+page.ts", "export const prerender = true;\nexport const maxDuration = 60;"],
    ["load.ts", "type Listener = (open: boolean) => void;"],
    ["load.py", "is_strict: bool = False\nretry_delay_seconds = 5"],
    ["settings.py", "DEBUG = True\n\nclass Meta:\n    abstract = True"],
  ];
  for (const [fileName, content] of clearWrites) assert.deepEqual(refusingRulesOf(fileName, content), [], content);
});
