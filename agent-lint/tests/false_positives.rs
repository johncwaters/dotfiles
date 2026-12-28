use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn hook_output(payload_text: &str) -> Output {
    let mut hook = Command::new(program())
        .args(["hook", "pre-edit", "--agent=claude"])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the hook starts");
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
            "nested.scss",
            "@supports not (background-clip: text) { .fallback { color: #111111; } }\n@layer utilities { .animate-pulse-glow { animation: pulse-glow 2s ease-in-out forwards; } .spinner { animation: spin 1s linear infinite; } }\n.icon { .label { margin-top: 2px; } }\n",
        ),
        (
            "kea_import_array_logic.ts",
            "import { actions, kea, listeners } from 'kea';\nexport const sampleLogic = kea<import('./types').LogicType[]>([listeners(({ actions }) => ({ load: () => actions.load() }))]);\n",
        ),
        (
            "indexed_import_call.ts",
            "declare function parse<T>(source: string): T;\nexport function readItemId(source: string): string { const itemId = parse<import('./types').Item['id']>(source); return itemId; }\n",
        ),
        ("flags.gd", "func retry(attempt):\n\tget_tree().create_timer(0.3 * pow(2, attempt)).timeout.connect(fetch)\n"),
        ("migrations/0051_backfill.py", "def forwards(apps, schema_editor):\n    return apps\n"),
        (
            "markup.tsx",
            "export function PlaceholderBar() { return <div className=\"animate-pulse h-4 w-24\" />; }\nexport function LinkRow() { return <a className=\"group\"><svg className=\"group-hover:translate-y-0.5\" /></a>; }\n",
        ),
        ("text.ts", "export const legalHeading = 'Section \u{00A7} 4.2';\nexport const rocketLabel = '\u{1F680} launch';\nexport const modeLine = 'transition: all stages done';\n"),
    ];
    let refused = [
        ("bad_any.py", "from typing import Annotated, Any\ndef accept(raw: Annotated[Any, 'meta']) -> int:\n    return int(raw)\n", "no-loose-types"),
        ("bad_splat.py", "def send(*data: int) -> None:\n    return None\n", "no-vague-names"),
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

#[test]
fn vague_names_booleans_and_zero_durations_allow_idiomatic_forms() {
    let passing = [
        ("fmt.rs", "use std::fmt;\nstruct Card;\nimpl fmt::Display for Card {\n    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {\n        write!(f, \"Card\")\n    }\n}\n"),
        ("point.rs", "struct Point { x: f64, y: f64 }\nfn move_to(x: f64, y: f64) -> Point { let (x, y) = (x, y); Point { x, y } }\n"),
        ("point.ts", "export function moveTo(x: number, y: number, z: number): number { return x + y + z; }\n"),
        ("point.py", "def move_to(x: float, y: float) -> float:\n    return x + y\n"),
        (
            "stmt.ts",
            "export function check(authEnabled: boolean, userLoggedIn: boolean, fileFound: boolean, tokenExpires: boolean, requestNeedsBody: boolean): boolean {\n  return authEnabled && userLoggedIn && fileFound && tokenExpires && requestNeedsBody;\n}\n",
        ),
        (
            "prep.ts",
            "export function check(inBounds: boolean, atEnd: boolean, betweenLines: boolean, withinLimit: boolean): boolean {\n  const outOfRange = !withinLimit;\n  return inBounds && atEnd && betweenLines && withinLimit && !outOfRange;\n}\n",
        ),
        ("encode.rs", "struct Writer;\nimpl Writer {\n    fn write_bool(&mut self, value: bool) -> bool { value }\n    fn encode(&mut self, value: bool) -> bool { value }\n}\n"),
        ("encode.py", "def encode_bool(value: bool) -> bytes:\n    return b'1' if value else b'0'\n"),
        ("zero.ts", "export const retryDelay = 0;\n"),
        ("zero.py", "RETRY_DELAY = 0\n"),
        ("zero.rs", "const TIMEOUT: u64 = 0;\n"),
        ("zero.dart", "const int retryDelay = 0;\n"),
    ];
    let refused = [
        ("bad_fmt.rs", "use std::fmt;\nstruct Card;\nimpl fmt::Display for Card {\n    fn fmt(&self, x: &mut fmt::Formatter<'_>) -> fmt::Result { write!(x, \"Card\") }\n}\n", "no-vague-names"),
        ("bad_solo.rs", "struct Solo { x: f64 }\n", "no-vague-names"),
        ("bad_bool.ts", "export function check(settled: boolean, sameStatus: boolean, selectedItem: boolean): boolean { return settled && sameStatus && selectedItem; }\n", "booleans-assert"),
        ("bad_encode.rs", "struct Writer;\nimpl Writer { fn write_file(&mut self, path: &str, atomic: bool) -> bool { !path.is_empty() && atomic } }\n", "booleans-assert"),
        ("bad_zero_let.ts", "export let retryDelay = 0;\n", "durations-name-their-unit"),
        ("bad_nonzero.rs", "const TIMEOUT: u64 = 30;\n", "durations-name-their-unit"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn scopes_suppressions_buttons_go_timers_rust_as_ref_and_vue_computed_avoid_false_positives() {
    let passing = [
        ("comp.py", "def summarize(first: list[int], second: list[int]) -> list[int]:\n    total = 0\n    for item in first:\n        total += item\n    return [item + total for item in second]\n"),
        ("same_import.py", "import os\ndef read_home() -> str:\n    import os\n    return os.getcwd()\n"),
        ("type_alias.ts", "type Key = string;\ntype Box<Key> = { value: Key };\nexport type Out = Box<number>;\n"),
        (
            "match_err.rs",
            "enum Problem { Missing, Broken }\nfn clean() -> Result<(), Problem> {\n    match step() {\n        Ok(()) => {},\n        Err(Problem::Missing) => {},\n        Err(other) => return Err(other),\n    }\n    Ok(())\n}\n",
        ),
        ("quote.rs", "fn expand() -> TokenStream {\n    quote! {\n        #[allow(dead_code)]\n        fn generated() {}\n    }\n}\n"),
        (
            "Combo.tsx",
            "export function Picker({ selectedOption, isOpen }: { selectedOption: { label: string } | null; isOpen: boolean }) {\n  return <button role=\"combobox\" aria-expanded={isOpen}>{selectedOption ? selectedOption.label : \"Select item\"}</button>;\n}\n",
        ),
        ("Btn.svelte", "<script lang=\"ts\">\nlet { children } = $props();\n</script>\n<button>{#if children}{@render children()}{:else}Save{/if}</button>\n"),
        (
            "bounded.go",
            "package net\nimport \"time\"\nfunc wait(ready <-chan struct{}) bool {\n\ttimer := time.NewTimer(time.Second)\n\tdefer timer.Stop()\n\tselect {\n\tcase <-ready:\n\t\treturn true\n\tcase <-timer.C:\n\t\treturn false\n\t}\n}\n",
        ),
        (
            "integration/sync_test.go",
            "package net\nimport (\n\t\"testing\"\n\t\"testing/synctest\"\n\t\"time\"\n)\nfunc TestClock(t *testing.T) {\n\tsynctest.Test(t, func(t *testing.T) {\n\t\ttime.Sleep(time.Second)\n\t})\n}\n",
        ),
        (
            "as_ref.rs",
            "struct Wrapper(String);\nimpl AsRef<str> for Wrapper { fn as_ref(&self) -> &str { &self.0 } }\ntrait Describe { fn describe(&self) -> usize; }\nimpl Describe for Wrapper {\n    fn describe(&self) -> usize { self.as_ref().describe() }\n}\n",
        ),
        ("Track.vue", "<script setup lang=\"ts\">\nimport { computed, ref } from \"vue\";\nconst trigger = ref(0);\nconst derived = computed(() => {\n  trigger.value;\n  return 1;\n});\n</script>\n"),
    ];
    let refused = [
        (
            "bad_comp.py",
            "def summarize(groups: list[list[int]]) -> list[list[int]]:\n    output: list[list[int]] = []\n    for item in groups:\n        output.append([item * 2 for item in item])\n    return output\n",
            "no-hidden-names",
        ),
        ("bad_import.py", "import os\ndef read_platform() -> str:\n    import sys as os\n    return os.platform\n", "no-hidden-names"),
        ("bad_shadow.ts", "const card = 1;\nexport function show(): number { const card = 2; return card; }\n", "no-hidden-names"),
        (
            "bad_match.rs",
            "enum Problem { Missing, Broken }\nfn clean() -> Result<(), Problem> {\n    match step() {\n        Ok(()) => {},\n        Err(_) => {},\n    }\n    Ok(())\n}\n",
            "no-suppressions",
        ),
        ("bad_allow.rs", "#[allow(dead_code)]\nfn expand() -> TokenStream { quote! { fn generated() {} } }\n", "no-suppressions"),
        (
            "BadCombo.tsx",
            "export function Picker({ selectedOption, isOpen }: { selectedOption: { label: string } | null; isOpen: boolean }) {\n  return <button aria-expanded={isOpen}>{selectedOption ? selectedOption.label : \"Select item\"}</button>;\n}\n",
            "constant-button-labels",
        ),
        ("BadBtn.svelte", "<script lang=\"ts\">\nlet { isSaving } = $props();\n</script>\n<button>{#if isSaving}Saving...{:else}Save{/if}</button>\n", "constant-button-labels"),
        ("bad_timer.go", "package net\nimport \"time\"\nfunc wait() { timer := time.NewTimer(time.Second); <-timer.C }\n", "no-timers"),
        (
            "integration/bad_sync_test.go",
            "package net\nimport (\n\t\"testing\"\n\t\"testing/synctest\"\n\t\"time\"\n)\nfunc TestClock(t *testing.T) {\n\tsynctest.Test(t, func(t *testing.T) { time.Sleep(time.Second) })\n\ttime.Sleep(time.Second)\n}\n",
            "no-timers",
        ),
        ("bad_as_ref.rs", "struct Node { child: Box<Node> }\nimpl Node { fn walk(&self) { self.child.as_ref().walk(); } }\n", "no-recursion"),
        ("BadVue.vue", "<script setup lang=\"ts\">\nimport { ref } from \"vue\";\nconst trigger = ref(0);\nconst plain = () => { trigger.value; };\n</script>\n", "no-known-mistakes"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn go_bounding_select_timer_reset_passes_while_standalone_reset_refuses() {
    let passing = [(
        "bounded_reset.go",
        "package net\nimport \"time\"\nfunc drain(incoming <-chan int) int {\n\ttimer := time.NewTimer(time.Second)\n\tdefer timer.Stop()\n\ttotal := 0\n\tfor {\n\t\tselect {\n\t\tcase value := <-incoming:\n\t\t\ttotal += value\n\t\t\ttimer.Reset(time.Second)\n\t\tcase <-timer.C:\n\t\t\treturn total\n\t\t}\n\t}\n}\n",
    )];
    let refused =
        [("bad_reset.go", "package net\nimport \"time\"\nfunc sleepWithReset() {\n\ttimer := time.NewTimer(0)\n\tdefer timer.Stop()\n\ttimer.Reset(time.Second)\n\t<-timer.C\n}\n", "no-timers")];
    assert_cases(&passing, &refused);
}

#[test]
fn review_regressions_pass_for_valid_edge_cases() {
    let passing = [
        (
            "lazy_timer.go",
            "package net\nimport \"time\"\nfunc wait(ready <-chan struct{}) bool {\n\tvar timer *time.Timer\n\ttimer = time.NewTimer(time.Second)\n\tdefer timer.Stop()\n\tselect {\n\tcase <-ready:\n\t\treturn true\n\tcase <-timer.C:\n\t\treturn false\n\t}\n}\n",
        ),
        (
            "wildcard_fallback.rs",
            "enum Problem { Missing, Broken }\nfn clean() -> Result<(), Problem> {\n    match step() {\n        Ok(()) => {},\n        Err(Problem::Missing) => {},\n        _ => return Err(Problem::Broken),\n    }\n    Ok(())\n}\n",
        ),
        ("GenericShadow.vue", "<script setup lang=\"ts\" generic=\"T extends Record<string, unknown>\">type Key = string; type Box<Key> = { value: Key }; export type Out = Box<number>;</script>\n"),
        ("out_var.ts", "type Key = string;\nexport interface Producer<out Key> { produce(): Key; }\nexport type Box<out Key> = () => Key;\nexport class Stream<const out Key> { value!: Key; }\n"),
    ];
    assert_cases(&passing, &[]);
}

#[test]
fn review_regressions_refuse_rust_and_go_bypass_shapes() {
    let refused = [
        (
            "vec_rc.rs",
            "use std::cell::RefCell;\nuse std::rc::Rc;\nstruct Node { children: Vec<Rc<RefCell<Node>>> }\nimpl Node { fn walk(&self) { for child in &self.children { child.borrow().walk(); } } }\n",
            "no-recursion",
        ),
        ("self_borrow.rs", "use std::borrow::Borrow;\nstruct Node;\nimpl Node { fn walk(&self) { self.borrow().walk(); } }\n", "no-recursion"),
        ("closure_select.go", "package net\nimport \"time\"\nfunc wait() { timer := time.NewTimer(time.Second); defer timer.Stop(); go func() { select { case <-timer.C: } }() }\n", "no-timers"),
        (
            "sibling_timer.go",
            "package net\nimport \"time\"\nfunc wait(ready <-chan struct{}, useFirst bool) {\n\tif useFirst { timer := time.NewTimer(time.Second); defer timer.Stop(); select { case <-ready: case <-timer.C: } }\n\tif !useFirst { timer := time.NewTimer(5 * time.Second); timer.Reset(5 * time.Second); timer.Stop() }\n}\n",
            "no-timers",
        ),
        (
            "guard_true.rs",
            "enum Problem { Missing, Broken }\nfn clean() -> Result<(), Problem> {\n    match step() { Ok(()) => {}, Err(_) if true => {}, Err(other) => return Err(other) }\n    Ok(())\n}\n",
            "no-suppressions",
        ),
        (
            "struct_wild.rs",
            "struct Problem { code: u32 }\nfn clean() -> Result<(), Problem> {\n    match step() { Ok(()) => {}, Err(Problem { .. }) => {}, Err(other) => return Err(other) }\n    Ok(())\n}\n",
            "no-suppressions",
        ),
        (
            "swallow_ok.rs",
            "enum Problem { Missing, Broken }\nfn clean() -> Result<i32, Problem> {\n    match step() { Ok(value) => return Ok(value), Err(Problem::Missing) => {}, Err(other) => { let _ = other; Ok(0) } }\n    Ok(0)\n}\n",
            "no-suppressions",
        ),
    ];
    assert_cases(&[], &refused);
}

#[test]
fn review_regressions_refuse_ui_scope_name_and_padded_bypass_shapes() {
    let pad = " ".repeat(600);
    let long_str = "a".repeat(300);
    let padded_rust = format!("use std::time::Duration;\nfn pause() {{ std::thread::sleep(Duration::from_secs({pad}5{pad})); }}\n");
    let padded_py = format!("import time\ntime.sleep(({pad}5{pad}))\n");
    let long_loop_py = format!("while \"{long_str}\":\n    step()\n");
    let refused = [
        (
            "plain_computed.ts",
            "declare function computed<T>(callback: () => T): T;\nconst item = { value: 1 };\nexport const derived = computed(() => { item.value; return 1; });\n",
            "no-known-mistakes",
        ),
        (
            "ComboProg.tsx",
            "export function Picker({ isLoading }: { isLoading: boolean }) { return <button role=\"combobox\">{isLoading ? \"Loading...\" : \"Select item\"}</button>; }\n",
            "constant-button-labels",
        ),
        ("ComboGen.tsx", "export function Picker() { return <button role=\"combobox\">Submit</button>; }\n", "action-button-labels"),
        (
            "Trail.svelte",
            "<script lang=\"ts\">\nlet { children } = $props();\nlet status = $state(\"idle\");\n</script>\n<button>{#if children}{@render children()} {status}{:else}Save{/if}</button>\n",
            "constant-button-labels",
        ),
        (
            "comp_iter.py",
            "def summarize(groups: list[list[int]]) -> list[int]:\n    for item in groups:\n        if item:\n            break\n    return [item * 2 for item in item]\n",
            "no-hidden-names",
        ),
        ("hex_f32.rs", "const TIMEOUT: u32 = 0x0f32;\n", "durations-name-their-unit"),
        ("multi_zero.dart", "const int retryDelay = 0\n  + 5000;\n", "durations-name-their-unit"),
        ("parse_bool.ts", "export function parseBool(strict: boolean): boolean { return strict; }\n", "booleans-assert"),
        ("padded_rust.rs", padded_rust.as_str(), "no-timers"),
        ("padded_py.py", padded_py.as_str(), "no-timers"),
        ("long_loop.py", long_loop_py.as_str(), "no-endless-loops"),
    ];
    assert_cases(&[], &refused);
}
