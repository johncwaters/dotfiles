import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { runGrowthRule } from "./harness.mjs";

const sleep = "await new Promise((resolve) => setTimeout(resolve, 50));";
const assertion = "assert.equal(runCount, 1);";

function writePayload(filePath, content) {
  return { tool_name: "Write", tool_input: { file_path: filePath, content } };
}

const deniedScenarios = [
  { name: "a constant sleep in a test", filePath: "flow.test.ts", content: `${sleep}\n${assertion}`, sample: sleep },
  { name: "a sleep on a named constant", filePath: "a.ts", content: "await setTimeout(SETTLE_MS);", sample: "await setTimeout(SETTLE_MS);" },
  { name: "a sleep on a number declared in the file", filePath: "a.ts", content: "const settleMs = 2 * 1000;\nawait sleep(settleMs);", sample: "await sleep(settleMs);" },
  { name: "a sleep in a poll loop", filePath: "poll.ts", content: `for (let attempt = 0; attempt < 40 && !isReady(); attempt += 1) {\n  ${sleep}\n}`, sample: sleep },
  { name: "a debounce", filePath: "field.tsx", content: "clearTimeout(timer);\ntimer = window.setTimeout(() => search(query), delayMs);", sample: "timer = window.setTimeout" },
  { name: "an interval", filePath: "a.js", content: "setInterval(refresh, refreshMs);", sample: "setInterval" },
  { name: "a browser test wait", filePath: "shot.mjs", content: "await page.waitForTimeout(900);", sample: "waitForTimeout(900)" },
  { name: "a loop on a deadline", filePath: "a.ts", content: "while (!isReady() && Date.now() < deadline) {\n  await nextChange();\n}", sample: "Date.now() < deadline" },
  { name: "a Python sleep and timer", filePath: "a.py", content: "time.sleep(RETRY_SECONDS)\nthreading.Timer(5, run).start()\nwhile time.monotonic() < deadline:\n    step()", sample: "threading.Timer", count: 3 },
  { name: "a Rust sleep and interval", filePath: "a.rs", content: "thread::sleep(Duration::from_millis(50));\nlet mut ticks = tokio::time::interval(period);\nwhile started.elapsed() < limit {}", sample: "from_millis(50)", count: 3 },
  { name: "a Go sleep and ticker", filePath: "a.go", content: "time.Sleep(2 * time.Second)\nticker := time.NewTicker(period)\nfor time.Now().Before(deadline) {\n}", sample: "2 * time.Second", count: 3 },
  { name: "a Dart timer and delay", filePath: "a.dart", content: "Timer(wait, close);\nawait Future.delayed(const Duration(milliseconds: 300));", sample: "milliseconds: 300", count: 2 },
  { name: "shell sleeps", filePath: "a.sh", content: "until is_ready; do sleep 0.1; done\nwhile (( SECONDS < end )); do step; done", sample: "sleep 0.1", count: 2 },
  { name: "a shell sleep in a loop condition, a case arm, and quotes", filePath: "a.sh", content: "SETTLE_SECONDS=5\nwhile sleep .5; do poll; done\ncase $1 in retry) sleep \"$SETTLE_SECONDS\" ;; esac", sample: "sleep .5", count: 2 },
  { name: "a sleep in an extensionless shell script", filePath: "tool", content: "#!/usr/bin/env bash\nsleep 5", sample: "sleep 5" },
  { name: "a clock read after a parenthesised condition", filePath: "a.py", content: "while (not ready()) and time.monotonic() < deadline:\n    step()", sample: "time.monotonic()" },
  { name: "a wrapped Rust condition", filePath: "a.rs", content: "while (is_open() || is_busy())\n    && started.elapsed() < limit\n{\n}", sample: "is_busy()" },
  { name: "a sleep on a named Go duration", filePath: "a.go", content: "const settle = 500 * time.Millisecond\ntime.Sleep(settle)", sample: "time.Sleep(settle)" },
  { name: "a timer in a component's script block", filePath: "a.vue", content: "<template><p>setTimeout(</p></template>\n<script setup>\nsetTimeout(refresh, 500)\n</script>", sample: "setTimeout(refresh, 500)" },
  { name: "a constant wait inside a race", filePath: "a.ts", content: "await Promise.race([work, sleep(5000)]);", sample: "sleep(5000)" },
];

for (const { name, filePath, content, sample, count = 1 } of deniedScenarios) {
  test(`${name} is refused`, () => {
    const hookProcess = runGrowthRule("ERROR: no-timers", writePayload(`/nonexistent/${filePath}`, content));
    const decision = JSON.parse(hookProcess.stdout).hookSpecificOutput;
    assert.equal(decision.permissionDecision, "deny");
    assert.match(decision.permissionDecisionReason, new RegExp(`it adds ${count} timer`));
    assert.ok(decision.permissionDecisionReason.includes(sample), decision.permissionDecisionReason);
    assert.match(decision.permissionDecisionReason, /Instead: await the event itself/);
  });
}

const allowedWrites = [
  { name: "a wait whose length the server sets", filePath: "a.ts", content: "await new Promise((resolve) => setTimeout(resolve, retryAfterMs));\nawait sleep(reply.retryAfterMs);\nawait setTimeout(baseMs * 2 ** attempt);" },
  { name: "a sleep helper", filePath: "a.ts", content: "const sleep = (milliseconds: number) => new Promise<void>((resolve) => { setTimeout(resolve, milliseconds); });" },
  { name: "a deadline on an outside call", filePath: "a.ts", content: "socket.setTimeout(5000);\nawait fetch(url, { signal: AbortSignal.timeout(5000) });\nspawnSync(command, { timeout: 5000 });" },
  { name: "a loop over things a clock selected", filePath: "a.ts", content: "for (const event of eventsSince(Date.now())) handle(event);\nwhile (queue.length > 0) stamp(queue.pop(), Date.now());" },
  { name: "timer text in strings and comments", filePath: "a.ts", content: `// ${sleep}\nconst example = '${sleep}';\nfunction setTimeout() {}` },
  { name: "a computed Python wait and a yield", filePath: "a.py", content: "await asyncio.sleep(retry_after)\nawait asyncio.sleep(0)\ndef sleep(seconds):\n    pass" },
  { name: "a computed Rust wait", filePath: "a.rs", content: "sleep(Duration::from_secs(retry_after)).await;" },
  { name: "a Go select deadline and computed wait", filePath: "a.go", content: "case <-time.After(limit):\ntime.Sleep(backoff)" },
  { name: "sleep as a shell argument or a computed length", filePath: "a.sh", content: "pmset -c sleep 1\nsleep \"$retry_after\"\nsleep infinity &\ntimeout 5 curl \"$url\"" },
  { name: "a cancellable wait of a computed length", filePath: "a.ts", content: "await new Promise((resolve) => {\n  signal.addEventListener('abort', resolve);\n  setTimeout(() => { signal.removeEventListener('abort', resolve); resolve(); }, retryAfterMs);\n});\nreturn setTimeout(retryAfterMs, undefined, { signal });" },
  { name: "a clock that declares setTimeout", filePath: "a.ts", content: "interface Clock { setTimeout(callback: () => void, delayMs: number): number; }\nconst clock = { setTimeout(callback, delayMs) { calls.push({ callback, delayMs }); } };" },
  { name: "an until field compared with the clock", filePath: "a.ts", content: "if (paused.until > Date.now()) skip();" },
  { name: "a parameter sharing a constant's name", filePath: "a.ts", content: "async function waitFor(delay: number) { await sleep(delay); }\nfunction price() { const delay = 200; return delay; }" },
  { name: "a one-line shell loop whose body prints the time", filePath: "a.sh", content: "for file in *.log; do echo \"$(date +%s) $file\"; done\nwhile read -r line; do echo \"$(date +%T) $line\"; done" },
];

for (const { name, filePath, content } of allowedWrites) {
  test(`${name} passes`, () => {
    const hookProcess = runGrowthRule("ERROR: no-timers", writePayload(`/nonexistent/${filePath}`, content));
    assert.equal(hookProcess.stdout, "");
    assert.equal(hookProcess.status, 0);
  });
}

test("an edit to a test file with existing sleeps passes when it adds none", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "block-fixed-sleep-"));
  const filePath = path.join(directory, "flow.test.ts");
  fs.writeFileSync(filePath, `${sleep}\n${assertion}\nconst label = "hi";\n`);
  const hookProcess = runGrowthRule("ERROR: no-timers", {
    tool_name: "Edit",
    tool_input: { file_path: filePath, old_string: 'const label = "hi";', new_string: 'const label = "hello";' },
  });
  fs.rmSync(directory, { recursive: true, force: true });
  assert.equal(hookProcess.stdout, "");
  assert.equal(hookProcess.status, 0);
});
