use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn hook_output(payload_text: &str) -> Output {
    let mut hook = Command::new(program()).args(["hook", "pre-edit", "--agent=claude"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("the hook starts");
    hook.stdin.take().expect("the hook reads stdin").write_all(payload_text.as_bytes()).expect("the payload is written");
    hook.wait_with_output().expect("the hook exits")
}

fn write_payload(file_name: &str, content: &str) -> String {
    json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": format!("/nonexistent/{file_name}"), "content": content }
    })
    .to_string()
}

fn assert_cases(passing: &[(&str, &str)], refused: &[(&str, &str, &str)]) {
    for &(file_name, content) in passing {
        let output = hook_output(&write_payload(file_name, content));
        assert!(output.status.success(), "{file_name}: status {:?}", output.status);
        assert!(output.stderr.is_empty(), "{file_name}: stderr {}", String::from_utf8_lossy(&output.stderr));
        assert!(output.stdout.is_empty(), "{file_name} unexpectedly refused: {}", String::from_utf8_lossy(&output.stdout));
    }
    for &(file_name, content, expected_rule) in refused {
        let output = hook_output(&write_payload(file_name, content));
        assert!(output.status.success(), "{file_name}: status {:?}", output.status);
        assert!(output.stderr.is_empty(), "{file_name}: stderr {}", String::from_utf8_lossy(&output.stderr));
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{file_name} was not refused for {expected_rule}"));
        let reason = reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().expect("the refusal carries text");
        assert!(reason.contains(&format!("ERROR: {expected_rule} refused")), "{file_name} expected {expected_rule}, got: {reason}");
    }
}

#[test]
fn recursion_allows_foreign_receivers_and_refuses_self_typed_receivers() {
    let passing = [
        ("handler.ts", "interface Runner { handle(): void; }\nclass Wrapper { constructor(private readonly next: Runner) {} handle(): void { this.next.handle(); } }\n"),
        ("handler.py", "class Handler:\n    def __init__(self, next_handler: object) -> None:\n        self.next = next_handler\n    def handle(self) -> None:\n        self.next.handle()\n"),
        ("handler.rs", "struct Node { checker: Checker<Node> }\nimpl Node { fn check(&self) { self.checker.check(); } }\n"),
        ("handler.go", "package chain\ntype Node struct { checker Checker[Node] }\nfunc (node *Node) Check() { node.checker.Check() }\n"),
    ];
    let refused = [
        (
            "node.ts",
            "class TreeNode { constructor(private readonly children: Record<string, TreeNode>) {} walk(): void { for (const child of Object.values(this.children)) child.walk(); } }\n",
            "no-recursion",
        ),
        (
            "node.py",
            "class TreeNode:\n    def __init__(self, next_node: 'TreeNode | None', children: list['TreeNode']) -> None:\n        self.next_node = next_node\n        self.children = list(children)\n    def walk(self) -> None:\n        if self.next_node:\n            self.next_node.walk()\n",
            "no-recursion",
        ),
        ("node.rs", "struct TreeNode { child: Option<Box<TreeNode>> }\nimpl TreeNode { fn walk(&self) { let Some(child) = &self.child else { return; }; child.walk(); } }\n", "no-recursion"),
        ("enum.rs", "enum Expr { Wrap(Box<Expr>), Leaf }\nimpl Expr { fn eval(&self) { if let Expr::Wrap(inner) = self { inner.eval(); } } }\n", "no-recursion"),
        ("node.go", "package tree\ntype TreeNode struct { children map[string]*TreeNode }\nfunc (node *TreeNode) Walk() { for _, child := range node.children { child.Walk() } }\n", "no-recursion"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn timers_allow_capped_backoff_and_own_rust_sleep_while_refusing_fixed_loops() {
    let passing = [
        (
            "retry.ts",
            "async function fetchWithRetry(): Promise<void> {\n  let delayMs = 100;\n  for (let attempt = 0; attempt < 5; attempt++) {\n    if (tryOnce()) return;\n    await new Promise((resolve) => setTimeout(resolve, delayMs));\n    delayMs *= 2;\n  }\n}\n",
        ),
        (
            "retry.py",
            "import time\ndef fetch_with_retry() -> None:\n    delay_seconds = 1\n    for _ in range(5):\n        if try_once():\n            return\n        time.sleep(delay_seconds)\n        delay_seconds *= 2\n",
        ),
        (
            "retry.rs",
            "use std::time::Duration;\nfn fetch_with_retry() {\n    let mut delay_ms = 100;\n    for _ in 0..5 {\n        if try_once() { return; }\n        std::thread::sleep(Duration::from_millis(delay_ms));\n        delay_ms *= 2;\n    }\n}\n",
        ),
        ("local_sleep.rs", "struct Scheduler;\nimpl Scheduler {\n    fn sleep(_ms: u64) {}\n    fn pause() { Self::sleep(50); }\n}\nfn run() { Scheduler::sleep(50); }\n"),
        (
            "retry.go",
            "package net\nimport \"time\"\nfunc fetchWithRetry() {\n\tdelayMs := 100\n\tfor attempt := 0; attempt < 5; attempt++ {\n\t\tif tryOnce() { return }\n\t\ttime.Sleep(time.Duration(delayMs) * time.Millisecond)\n\t\tdelayMs *= 2\n\t}\n}\n",
        ),
        ("retry.sh", "DELAY=1\nuntil ready; do\n  sleep \"$DELAY\"\n  DELAY=$((DELAY * 2))\ndone\n"),
    ];
    let refused = [
        (
            "poll.ts",
            "async function backoff(): Promise<void> { let delayMs = 100; delayMs *= 2; }\nasync function fixed(): Promise<void> { const delayMs = 100; await new Promise((resolve) => setTimeout(resolve, delayMs)); }\n",
            "no-timers",
        ),
        ("poll.py", "import time\ndef backoff() -> None:\n    delay_seconds = 1\n    delay_seconds *= 2\ndef fixed() -> None:\n    delay_seconds = 1\n    time.sleep(delay_seconds)\n", "no-timers"),
        (
            "poll.rs",
            "use std::time::Duration;\nfn backoff() { let mut delay_ms = 100; delay_ms *= 2; }\nfn fixed() { let delay_ms = 100; std::thread::sleep(Duration::from_millis(delay_ms)); }\n",
            "no-timers",
        ),
        (
            "poll.go",
            "package net\nimport \"time\"\nfunc backoff() { delayMs := 100; delayMs *= 2 }\nfunc fixed() { delayMs := 100; time.Sleep(time.Duration(delayMs) * time.Millisecond) }\n",
            "no-timers",
        ),
        ("poll.sh", "backoff() {\n  DELAY=1\n  DELAY=$((DELAY * 2))\n}\nfixed() {\n  DELAY=1\n  sleep \"$DELAY\"\n}\n", "no-timers"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn python_offloads_and_subprocess_check_allow_safe_patterns() {
    let passing = [
        ("offload.py", "import asyncio\nimport subprocess\nasync def run_git() -> None:\n    await asyncio.to_thread(subprocess.run, ['git', 'status'], check=True)\n"),
        (
            "thread_kwargs.py",
            "import subprocess\nimport threading\ndef launch() -> None:\n    worker = threading.Thread(target=subprocess.run, args=(['git', 'status'],), kwargs={'check': True})\n    worker.start()\n",
        ),
        (
            "executor_req.py",
            "import asyncio\nimport requests\nasync def load(target_url: str) -> object:\n    loop = asyncio.get_running_loop()\n    return await loop.run_in_executor(None, requests.get, target_url)\n",
        ),
    ];
    let refused = [
        ("direct_block.py", "import subprocess\nasync def run_git() -> None:\n    subprocess.run(['git', 'status'], check=True)\n", "no-lost-async-work"),
        ("missing_check.py", "import asyncio\nimport subprocess\nasync def run_git() -> None:\n    await asyncio.to_thread(subprocess.run, ['git', 'status'])\n", "subprocess-check"),
        (
            "anyio_missing_check.py",
            "from anyio.to_thread import run_sync\nimport subprocess\nasync def run_git() -> None:\n    await run_sync(subprocess.run, ['git', 'status'])\n",
            "subprocess-check",
        ),
        (
            "local_submit.py",
            "from collections.abc import Callable\nimport urllib.request\ndef submit(worker: Callable[[str], bytes], target_url: str) -> bytes:\n    return worker(target_url)\nasync def fetch(target_url: str) -> bytes:\n    return submit(urllib.request.urlopen, target_url)\n",
            "no-lost-async-work",
        ),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn button_labels_and_effect_hooks_skip_non_reactive_and_non_react_patterns() {
    let passing = [
        ("Card.vue", "<template><button>{{ label }}</button></template>\n"),
        ("Account.tsx", "export function AccountButton({ accountLabel }: { accountLabel?: string }) { return <button aria-busy={isBusy}>{accountLabel ?? 'Save account'}</button>; }\n"),
        ("effects.ts", "import { useEffect } from './local-effects';\nexport function boot(): void { useEffect(); }\n"),
        ("tool.ts", "interface Tool { useEffect(): void; }\nexport function runTool(tool: Tool): void { tool.useEffect(); }\n"),
    ];
    let refused = [
        ("Card.vue", "<template><button>{{ statusLabel(isSaving) }}</button></template>\n", "constant-button-labels"),
        ("Count.tsx", "export function ItemsButton({ itemCount }: { itemCount: number }) { return <button>Delete ({itemCount})</button>; }\n", "constant-button-labels"),
        (
            "StateFallback.tsx",
            "export function SaveButton() { const [statusLabel, setStatusLabel] = useState(''); const label = statusLabel ?? 'Save'; return <button onClick={() => setStatusLabel('Saving...')}>{label}</button>; }\n",
            "constant-button-labels",
        ),
        (
            "BoolFallback.tsx",
            "export function SaveButton({ props }: { props: { isSaving: boolean } }) { const label = props.isSaving || 'Save'; return <button>{label}</button>; }\n",
            "constant-button-labels",
        ),
        ("Hook.tsx", "import * as React from 'react';\nexport function Widget() { const copy = { ...React }; copy.useEffect(() => {}); return <div />; }\n", "no-effect-hooks"),
        ("TypedReact.tsx", "import type React from 'react';\nexport function boot(hooks: typeof React | undefined): void { hooks?.useEffect(() => {}); }\n", "no-effect-hooks"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn python_types_rust_leak_ruff_style_suppressions_names_and_ui_slop_avoid_false_positives() {
    let passing = [
        ("meta.py", "from typing import Annotated, Any, Literal\ndef accept(kind: Literal['Any'], count: Annotated[int, Any]) -> int:\n    return count\n"),
        ("shadow.py", "from custom_schema import Any\ndef parse(node: Any) -> Any:\n    return node\n"),
        ("leak.rs", "struct Pool;\nimpl Pool {\n    fn leak(&self) {}\n    fn check(&self) { self.leak(); }\n}\nfn drain(pool: &Pool) { pool.leak(); }\n"),
        ("compact.py", "import os, sys\ndef read_env() -> str:\n    name = os.name; return name + sys.platform\n"),
        ("payload.test.ts", "export const retryPolicy = { skip: true, only: false };\n"),
        ("schema.py", "from typing import TypedDict\nclass WireEvent(TypedDict):\n    data: str\n    timeout: int\n    enabled: bool\n"),
        (
            "impl.ts",
            "import type { ExternalCodec } from 'codec-lib';\nexport class LocalCodec implements ExternalCodec {\n  readonly timeout: number;\n  constructor(readonly data: string, readonly enabled: boolean, limitSeconds: number) { this.timeout = limitSeconds; }\n}\n",
        ),
        ("styles.css", ".nav-link:hover svg { transform: translateY(2px); }\n.card { box-shadow: 0 0 12px rgb(10% 10% 10% / 20%); border-color: hsl(none 0% 50%); }\n"),
        (
            "markup.tsx",
            "export function PlaceholderBar() { return <div className=\"animate-pulse h-4 w-24\" />; }\nexport function LinkRow() { return <a className=\"group\"><svg className=\"group-hover:translate-y-0.5\" /></a>; }\n",
        ),
        ("text.ts", "export const legalHeading = 'Section \u{00A7} 4.2';\nexport const rocketLabel = '\u{1F680} launch';\nexport const modeLine = 'transition: all stages done';\n"),
    ];
    let refused = [
        ("bad_any.py", "from typing import Annotated, Any\ndef accept(raw: Annotated[Any, 'meta']) -> int:\n    return int(raw)\n", "no-loose-types"),
        ("bad_leak.rs", "type Bytes = Vec<u8>;\nfn leak_box(items: Bytes) -> &'static mut [u8] { items.leak() }\nfn other(items: usize) { let _ = items; }\n", "no-risky-rust"),
        ("bad_skip.test.ts", "const options = { skip: true };\ntest.each([1])('works', options, () => {});\n", "no-suppressions"),
        (
            "bad_impl.ts",
            "interface LocalCodec { data: string; }\nexport class LocalImpl implements LocalCodec {\n  readonly data: string;\n  constructor(data: string) { this.data = data; }\n}\n",
            "no-vague-names",
        ),
        ("bad_pulse_dot.tsx", "export function StatusDot() { return <span className=\"inline-block h-2 w-2 rounded-full bg-green-500 animate-pulse\" />; }\n", "ui-slop-styles"),
        ("bad_pulse_badge.tsx", "export function LiveBadge() { return <Badge className=\"animate-pulse\" label=\"Live\" />; }\n", "ui-slop-styles"),
        ("bad_transition.ts", "export const cardStyle = 'transition: all .2s ease';\n", "ui-slop-styles"),
        ("bad_section.html", "<h2>\u{00A7} Overview</h2>\n", "ui-slop-markup"),
    ];
    assert_cases(&passing, &refused);
}
