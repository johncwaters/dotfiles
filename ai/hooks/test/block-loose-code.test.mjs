import assert from "node:assert/strict";
import { test } from "node:test";
import { runGrowthRule } from "./harness.mjs";

function isDenied(title, filePath, content) {
  const hookProcess = runGrowthRule(title, { tool_name: "Write", tool_input: { file_path: `/tmp/loose-code/${filePath}`, content } });
  assert.equal(hookProcess.status, 0);
  return hookProcess.stdout !== "" && JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecision === "deny";
}

const wrappedBody = "function ship(order) {\n  const label = labelOf(order);\n  if (order.isPaid) {\n    pack(order);\n    print(label);\n    send(order);\n  }\n}";
const guards = [
  {
    title: "ERROR: no-loose-types",
    denied: [["a.ts", "const invoice: any = load();"], ["a.ts", "const invoice = load() as any;"], ["a.ts", "type Row = Record<string, any>;"], ["a.ts", "const rows: (any | null)[] = [];"], ["a.vue", "<script lang=\"ts\">\nconst invoice: any = load();\n</script>"], ["a.py", "from typing import Any\n\ndef load(row: dict[str, Any]) -> None:\n    pass"]],
    allowed: [["a.ts", "import { string, any, array } from 'valibot';"], ["a.ts", "const invoice: unknown = load();\nif (rows.some(any)) stop('as any');"], ["a.tsx", "const help = <p>\n  Tell us if there is any\n  unsaved work.\n</p>;"], ["a.py", "from typing import Any\nhas_unpaid = any(row.is_due for row in rows)"], ["a.js", "const pick = { any: 1 };"]],
  },
  {
    title: "ERROR: no-nested-ternaries",
    denied: [["a.ts", "const label = isPaid ? 'paid' : isLate ? 'late' : 'due';"], ["a.vue", "<script>\nconst label = isPaid ? 'paid' : isLate ? 'late' : 'due';\n</script>"]],
    allowed: [["a.ts", "const label = isPaid ? 'paid' : 'due';\nconst total = price?.amount ?? 0;"], ["a.js", wrappedBody], ["a.rs", "fn send(is_paid: bool) { if is_paid { pack(); label(); ship(); } }"]],
  },
  {
    title: "ERROR: no-endless-loops",
    denied: [["a.ts", "for (;;) step();"], ["a.svelte", "<script>\nfor (;;) step();\n</script>"], ["a.dart", "while (true) {\n  await step();\n}"], ["a.py", "while True:\n    step()"], ["a.sh", "while true; do step; done"]],
    allowed: [["a.ts", "for (let i = 0; i < 3; i++) step(i);"], ["a.py", "while queue:\n    step(queue.pop())"], ["a.sh", "while read -r line; do step \"$line\"; done"]],
  },
  {
    title: "ERROR: no-risky-rust",
    denied: [["a.rs", "fn read(start: *const u8) -> u8 { unsafe { *start } }"], ["a.rs", "macro_rules! square { ($side:expr) => { $side * $side }; }"], ["a.rs", "let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();"], ["a.rs", "std::mem::forget(guard);"]],
    allowed: [["a.rs", "#![forbid(unsafe_code)]\nlet (sender, receiver) = mpsc::channel(32);\nlet price_of: fn(&Card) -> u32 = list_price;"], ["a.rs", "let cache: LruCache<u32, u32> = LruCache::unbounded();"]],
  },
];

for (const { title, denied, allowed } of guards) {
  test(`${title} denies what it names and passes the plain form`, () => {
    for (const [filePath, content] of denied) assert.equal(isDenied(title, filePath, content), true, content);
    for (const [filePath, content] of allowed) assert.equal(isDenied(title, filePath, content), false, content);
  });
}

test("an agy edit in chunks adding an endless loop is denied in agy's reply shape", () => {
  const agyEdit = {
    hookEventName: "PreToolUse",
    conversationId: "agy-conversation",
    toolCall: { name: "replace_file_content", args: { TargetFile: "/nonexistent/parse.ts", ReplacementChunks: [{ TargetContent: "parse();", ReplacementContent: "while (true) parse();" }] } },
  };
  const hookProcess = runGrowthRule("ERROR: no-endless-loops", agyEdit, {}, process.cwd(), ["--agent=agy"]);
  assert.equal(JSON.parse(hookProcess.stdout).decision, "deny");
});
