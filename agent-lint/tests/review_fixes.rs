use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn hook_output(agent: &str, payload_text: &str) -> Output {
    let mut hook = Command::new(program())
        .args(["hook", "pre-edit", &format!("--agent={agent}")])
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the hook starts");
    hook.stdin.take().expect("the hook reads stdin").write_all(payload_text.as_bytes()).expect("the payload is written");
    hook.wait_with_output().expect("the hook exits")
}

fn hook_output_in(agent: &str, working_dir: &std::path::Path, payload_text: &str) -> Output {
    let mut hook = Command::new(program())
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .args(["hook", "pre-edit", &format!("--agent={agent}")])
        .current_dir(working_dir)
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
        let output = hook_output("claude", &write_payload(file_name, content));
        assert!(output.status.success(), "{file_name}: status {:?}", output.status);
        assert!(output.stderr.is_empty(), "{file_name}: stderr {}", String::from_utf8_lossy(&output.stderr));
        assert!(output.stdout.is_empty(), "{file_name} unexpectedly refused: {}", String::from_utf8_lossy(&output.stdout));
    }
    for &(file_name, content, expected_rule) in refused {
        let output = hook_output("claude", &write_payload(file_name, content));
        assert!(output.status.success(), "{file_name}: status {:?}", output.status);
        assert!(output.stderr.is_empty(), "{file_name}: stderr {}", String::from_utf8_lossy(&output.stderr));
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{file_name} was not refused for {expected_rule}"));
        let reason = reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().expect("the refusal carries text");
        assert!(reason.contains(&format!("ERROR: {expected_rule} refused")), "{file_name} expected {expected_rule}, got: {reason}");
    }
}

fn assert_refused_payload(agent: &str, working_dir: Option<&std::path::Path>, payload: &str, expected_rule: &str) {
    let output = match working_dir {
        Some(directory) => hook_output_in(agent, directory, payload),
        None => hook_output(agent, payload),
    };
    assert!(output.status.success(), "status {:?}", output.status);
    assert!(output.stderr.is_empty(), "stderr {}", String::from_utf8_lossy(&output.stderr));
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("expected refusal for {expected_rule}"));
    let reason = reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().or_else(|| reply["reason"].as_str()).or_else(|| reply["message"].as_str()).expect("the refusal carries text");
    assert!(reason.contains(&format!("ERROR: {expected_rule} refused")), "expected {expected_rule}, got: {reason}");
}

fn assert_passing_payload(agent: &str, working_dir: Option<&std::path::Path>, payload: &str) {
    let output = match working_dir {
        Some(directory) => hook_output_in(agent, directory, payload),
        None => hook_output(agent, payload),
    };
    assert!(output.status.success(), "status {:?}", output.status);
    assert!(output.stderr.is_empty(), "stderr {}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stdout.is_empty(), "unexpected refusal: {}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn button_labels_allow_item_a11y_and_plain_icon_pairs_while_refusing_state() {
    let passing = [
        (
            "RemoveRow.tsx",
            "export function RemoveRow({ item, onRemove }: { item: { id: string; name: string }; onRemove: (id: string) => void }) { return <button type=\"button\" onClick={() => onRemove(item.id)} aria-label={`Delete ${item.name}`}><svg /></button>; }\n",
        ),
        (
            "Disclosure.tsx",
            "export function Disclosure({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) { return <button type=\"button\" onClick={toggle} aria-expanded={isOpen}>{isOpen ? <ChevronUp /> : <ChevronDown />}Details</button>; }\n",
        ),
        ("RemoveRow.vue", "<template><button type=\"button\" :aria-label=\"`Delete ${item.name}`\" @click=\"onRemove(item.id)\"><svg /></button></template>\n"),
        ("RemoveRow.svelte", "<button type=\"button\" aria-label={`Delete ${item.name}`} on:click={() => onRemove(item.id)}><svg /></button>\n"),
        (
            "CopyButton.tsx",
            "export function CopyButton({ shortcut, onCopy }: { shortcut?: string; onCopy: () => void }) { return <button type=\"button\" onClick={onCopy} title={shortcut ? `Copy (${shortcut})` : 'Copy'}>Copy</button>; }\n",
        ),
    ];
    let refused = [
        (
            "VisibleState.tsx",
            "export function Save({ isSaving, save }: { isSaving: boolean; save: () => void }) { return <button type=\"button\" onClick={save}>{isSaving ? 'Saving...' : 'Save'}</button>; }\n",
            "constant-button-labels",
        ),
        (
            "A11yToggle.tsx",
            "export function Toggle({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) { return <button type=\"button\" onClick={toggle} aria-label={isOpen ? 'Close' : 'Open'}><svg /></button>; }\n",
            "constant-button-labels",
        ),
        (
            "A11yBusy.tsx",
            "export function Busy({ save }: { save: () => void }) { return <button type=\"button\" onClick={save} aria-label=\"Saving...\"><svg /></button>; }\n",
            "constant-button-labels",
        ),
        (
            "TitleToggle.tsx",
            "export function Toggle({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) { return <button type=\"button\" onClick={toggle} title={isOpen ? 'Close' : 'Open'}><svg /></button>; }\n",
            "constant-button-labels",
        ),
        (
            "SpinnerTernary.tsx",
            "export function Save({ isLoading, save }: { isLoading: boolean; save: () => void }) { return <button type=\"button\" onClick={save}>{isLoading ? <Spinner /> : <SaveIcon />}Save</button>; }\n",
            "constant-button-labels",
        ),
        (
            "LoaderTernary.tsx",
            "export function Save({ isLoading, save }: { isLoading: boolean; save: () => void }) { return <button type=\"button\" onClick={save}>{isLoading ? <Loader2 /> : <SaveIcon />}Save</button>; }\n",
            "constant-button-labels",
        ),
        (
            "A11yCount.tsx",
            "export function Purge({ itemCount, purge }: { itemCount: number; purge: () => void }) { return <button type=\"button\" onClick={purge} aria-label={`Delete ${itemCount} items`}><svg /></button>; }\n",
            "constant-button-labels",
        ),
        (
            "EmptyLabelA11y.tsx",
            "export function Toggle({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) { return <Button label=\"\" onClick={toggle} aria-label={isOpen ? 'Close' : 'Open'}><svg /></Button>; }\n",
            "constant-button-labels",
        ),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn button_labels_treat_symbol_only_visible_text_like_an_icon() {
    let passing = [
        (
            "DeleteSymbol.tsx",
            "export const Remove = ({ item, onRemove }: { item: { id: string; name: string }; onRemove: (id: string) => void }) => <button type=\"button\" onClick={() => onRemove(item.id)} aria-label={`Delete ${item.name}`}>\u{00d7}</button>;\n",
        ),
        ("DeleteSymbol.svelte", "<button type=\"button\" aria-label={`Delete ${item.name}`} on:click={() => onRemove(item.id)}>\u{00d7}</button>\n"),
        ("DeleteEntity.svelte", "<button type=\"button\" aria-label={`Delete ${item.name}`} on:click={() => onRemove(item.id)}>&times;</button>\n"),
        (
            "CopyElementLabel.tsx",
            "export const Copy = ({ shortcut, onCopy }: { shortcut?: string; onCopy: () => void }) => <Button type=\"button\" onClick={onCopy} label={<span>Copy</span>} title={shortcut ? `Copy (${shortcut})` : 'Copy'} />;\n",
        ),
    ];
    let refused = [
        (
            "StarToggle.tsx",
            "export const Star = ({ isStarred, toggle }: { isStarred: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} aria-label={isStarred ? 'Unstar' : 'Star'}>\u{2605}</button>;\n",
            "constant-button-labels",
        ),
        (
            "CloseSymbol.tsx",
            "export const Close = ({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} title={isOpen ? 'Close' : 'Open'}>\u{00d7}</button>;\n",
            "constant-button-labels",
        ),
        ("StarToggle.svelte", "<button type=\"button\" aria-label={isStarred ? 'Unstar' : 'Star'} on:click={toggle}>\u{2605}</button>\n", "constant-button-labels"),
        ("CloseEntity.svelte", "<button type=\"button\" title={isOpen ? 'Close' : 'Open'} on:click={toggle}>&times;</button>\n", "constant-button-labels"),
        ("ZeroPaddedEntity.svelte", "<button type=\"button\" title={isOpen ? 'Close' : 'Open'} on:click={toggle}>&#00000215;</button>\n", "constant-button-labels"),
        ("LegacyEntity.html", "<button type=\"button\" title=\"{isOpen ? 'Close' : 'Open'}\">&times</button>\n", "constant-button-labels"),
        (
            "CircledSymbol.tsx",
            "export const Close = ({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} title={isOpen ? 'Close' : 'Open'}>\u{24e7}</button>;\n",
            "constant-button-labels",
        ),
        (
            "InfoEmoji.tsx",
            "export const Info = ({ isOpen, toggle }: { isOpen: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} title={isOpen ? 'Hide' : 'Show'}>\u{2139}\u{fe0f}</button>;\n",
            "constant-button-labels",
        ),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn button_labels_refuse_escaped_and_icon_expression_symbol_buttons() {
    let refused = [
        (
            "StarEscape.tsx",
            "export const Star = ({ isStarred, toggle }: { isStarred: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} aria-label={isStarred ? 'Unstar' : 'Star'}>{'\\u2605'}</button>;\n",
            "constant-button-labels",
        ),
        ("CloseAtHtml.svelte", "<button type=\"button\" title={isOpen ? 'Close' : 'Open'} on:click={toggle}>{@html '&times;'}</button>\n", "constant-button-labels"),
        ("StarAtRender.svelte", "<button type=\"button\" aria-label={isStarred ? 'Unstar' : 'Star'} on:click={toggle}>{@render starIcon()}</button>\n", "constant-button-labels"),
        (
            "StarNullComment.tsx",
            "export const Star = ({ isStarred, toggle }: { isStarred: boolean; toggle: () => void }) => <button type=\"button\" onClick={toggle} aria-label={isStarred ? 'Unstar' : 'Star'}>{/*#__PURE__*/}{null}\u{2605}</button>;\n",
            "constant-button-labels",
        ),
        (
            "LabelIcon.tsx",
            "export const Star = ({ isStarred, toggle }: { isStarred: boolean; toggle: () => void }) => <Button type=\"button\" onClick={toggle} label={<StarIcon />} aria-label={isStarred ? 'Unstar' : 'Star'} />;\n",
            "constant-button-labels",
        ),
        (
            "LabelEscape.tsx",
            "export const Star = ({ isStarred, toggle }: { isStarred: boolean; toggle: () => void }) => <Button type=\"button\" onClick={toggle} label={'\\u2605'} aria-label={isStarred ? 'Unstar' : 'Star'} />;\n",
            "constant-button-labels",
        ),
        ("LabelEscape.vue", "<template><Button type=\"button\" :label=\"'\\u00d7'\" :aria-label=\"isOpen ? 'Close' : 'Open'\" /></template>\n", "constant-button-labels"),
    ];
    assert_cases(&[], &refused);
}

#[test]
fn endless_loops_and_ui_slop_handle_destructuring_nested_css_and_font_sizes() {
    let passing = [
        (
            "drain.go",
            "package read\nfunc drain(reader interface{ Next() (string, bool) }) {\n\thasMore := true\n\tfor hasMore {\n\t\tvar line string\n\t\tline, hasMore = reader.Next()\n\t\tprint(line)\n\t}\n}\n",
        ),
        ("drain.py", "def drain(stream: object) -> None:\n    has_more = True\n    while has_more:\n        line, has_more = stream.read()\n        print(line)\n"),
        (
            "drain.ts",
            "export function drain(reader: { next(): [string, boolean] }): void {\n  let hasMore = true;\n  let line = '';\n  while (hasMore) {\n    [line, hasMore] = reader.next();\n    console.log(line);\n  }\n}\n",
        ),
        (
            "drain_obj_default.ts",
            "export function drain(reader: { next(): { hasMore?: boolean } }): void {\n  let hasMore = true;\n  while (hasMore) {\n    ({ hasMore = false } = reader.next());\n  }\n}\n",
        ),
        (
            "drain.rs",
            "fn drain(mut reader: impl Iterator<Item = (String, bool)>) {\n    let mut has_more = true;\n    let mut line;\n    while has_more {\n        (line, has_more) = reader.next().unwrap_or_default();\n        println!(\"{line}\");\n    }\n}\n",
        ),
        (
            "drain_rs_shapes.rs",
            "struct Step { has_more: bool }\nfn drain(mut reader: impl Iterator<Item = [bool; 2]>, mut steps: impl Iterator<Item = Step>) {\n    let mut has_more = true;\n    let mut first;\n    while has_more {\n        [first, has_more] = reader.next().unwrap_or([false, false]);\n        let _ = first;\n    }\n    let mut is_running = true;\n    while is_running {\n        Step { has_more: is_running } = steps.next().unwrap_or(Step { has_more: false });\n    }\n}\n",
        ),
        ("badge.css", ".badge-icon {\n  position: absolute;\n  top: 4px;\n  &.compact {\n    top: 2px;\n  }\n}\n"),
        ("badge.scss", ".badge-icon {\n  position: absolute;\n  top: 4px;\n  &::after {\n    top: 2px;\n  }\n}\n"),
        ("badge-media.css", ".badge-icon {\n  top: 4px;\n  @media (min-width: 640px) {\n    position: absolute;\n  }\n}\n"),
        ("card.css", ".card { box-shadow: 0 0 12px rgb(var(--shadow-rgb) / 15%); }\n.card:hover { transform: scale(1.0); }\n"),
        ("Card.tsx", "export const Card = () => <div className=\"hover:scale-100\">Card</div>;\n"),
        ("hero-supports.sass", "$prefix: hero\n@supports not (-webkit-background-clip: text)\n  .#{$prefix}-title\n    color: #111111\n"),
        ("card-bem.scss", ".card-icon {\n  &__label {\n    margin-top: 8px;\n  }\n}\n"),
        ("fonts.tsx", "export const styles = `@font-face { font-weight: 800; }`;\n"),
        ("tokens.sass", ".t-xs\n  font-size: 12px\n.t-sm\n  font-size: 14px\n.t-md\n  font-size: 16px\n.t-lg\n  font-size: 20px\n.t-xl\n  font-size: 24px\n"),
        ("scale.css", ".a { font-size: 12px; }\n.b { font-size: 14px; }\n.c { font-size: 16px; }\n.d { font-size: 20px; }\n.e { font-size: 14px !important; }\n"),
        ("guide.mdx", "# Type scale\n\nUse `text-xs`, `text-sm`, `text-base`, `text-lg`, and `text-xl` for headings.\n"),
        ("SafeLink.tsx", "export const Link = () => <a href=\"https://example.com\" className=\"text-sm\">Go</a>;\n"),
    ];
    let refused = [
        ("stuck.ts", "export function drain(reader: { next(): string }): void {\n  const hasMore = true;\n  while (hasMore) { console.log(reader.next()); }\n}\n", "no-endless-loops"),
        ("inflow-icon.css", ".badge-icon {\n  top: 4px;\n  &.compact {\n    top: 2px;\n  }\n}\n", "ui-slop-styles"),
        ("glow.css", ".card { box-shadow: 0 0 20px rgba(99, 102, 241, 0.4); }\n", "ui-slop-styles"),
        ("glow-alpha-var.css", ".card { box-shadow: 0 0 20px rgba(99, 102, 241, var(--glow-alpha)); }\n", "ui-slop-styles"),
        ("grow.css", ".card:hover { transform: scale(1.05); }\n", "ui-slop-styles"),
        ("Grow.tsx", "export const Card = () => <div className=\"hover:scale-105\">Card</div>;\n", "ui-slop-styles"),
        ("GrowTwoAxis.tsx", "export const Card = () => <div className=\"hover:scale-[1.05_1.05]\">Card</div>;\n", "ui-slop-styles"),
        (
            "FontUtf8Panic.tsx",
            "export const leaked: any = 1;\nexport const fontRule = `@font-face { font-weight: 800; }`;\nexport const badge = \"\u{2014}12345\" && { ok: true };\n",
            "no-loose-types",
        ),
        ("FontUnclosedStr.tsx", "const prefix = \"@font-face {\";\nexport const Card = () => <div className=\"font-black\">Hi</div>;\n", "ui-slop-styles"),
        ("hero-clip.sass", ".hero-title\n  -webkit-background-clip: text\n", "ui-slop-styles"),
        ("icon-nudge.scss", ".card-icon { margin-top: 8px; }\n", "ui-slop-styles"),
        ("UrlSizes.tsx", "export const Link = () => <a href=\"https://example.com\" className=\"text-xs text-sm text-base text-lg text-xl text-2xl\">Go</a>;\n", "ui-font-sizes"),
        ("ClsxSizes.mdx", "# Demo\n\n<div className={clsx(`text-xs text-sm text-base text-lg text-xl`)}>Hi</div>\n", "ui-font-sizes"),
    ];
    assert_cases(&passing, &refused);
    assert_svg_chart_and_style_tells();
}

fn assert_svg_chart_and_style_tells() {
    let passing = [
        ("svg-chart-block.css", ".chart svg { display: block; margin-top: 8px; }\n"),
        ("svg-chart-width.css", "svg.sparkline { width: 100%; margin-top: 12px; }\n"),
        ("svg-chart-nested.scss", ".chart svg {\n  display: block;\n  &.tall {\n    margin-top: 8px;\n  }\n}\n"),
        ("svg-chart-attr.css", "svg[aria-label=\"a .icon, b\"] { display: block; margin-top: 8px; }\n"),
    ];
    let refused = [
        ("inline-svg-nudge.css", "svg { margin-top: 2px; }\n", "ui-slop-styles"),
        ("svg-class-nudge.css", ".svg { display: block; margin-top: 2px; }\n", "ui-slop-styles"),
        ("svg-max-width-nudge.css", "svg { max-width: 100%; margin-top: 2px; }\n", "ui-slop-styles"),
        ("icon-block-nudge.css", ".row-icon { display: block; margin-top: 2px; }\n", "ui-slop-styles"),
        ("mixed-svg-icon.css", ".chart svg, .row-icon { display: block; margin-top: 8px; }\n", "ui-slop-styles"),
        ("icon-nested-svg.scss", ".row-icon { &, svg { display: block; margin-top: 2px; } }\n", "ui-slop-styles"),
        ("icon-active-svg.scss", ".row-icon { display: block; &.active, svg { margin-top: 2px; } }\n", "ui-slop-styles"),
        ("svg-class-nested.scss", ".svg { &, svg { display: block; margin-top: 2px; } }\n", "ui-slop-styles"),
        ("card-nested-svg.scss", ".card { display: block; &.compact, svg { margin-top: 2px; } }\n", "ui-slop-styles"),
        ("svg-supports-child.css", "svg { margin-top: 2px; @supports not (display: block) { color: currentColor; } }\n", "ui-slop-styles"),
        ("svg-attr-child.css", "svg { margin-top: 2px; &[style*=\"display: block\"] { margin-top: 0; } }\n", "ui-slop-styles"),
        ("svg-container-child.css", "svg { margin-top: 2px; @container (width: 100%) { color: currentColor; } }\n", "ui-slop-styles"),
        ("svg-string-block.css", "svg { content: \"display: block\"; margin-top: 2px; }\n", "ui-slop-styles"),
        ("svg-url-block.css", "svg { background: url(data:image/svg+xml,display:block); margin-top: 2px; }\n", "ui-slop-styles"),
        ("svg-custom-prop.css", "svg { --note: display: block; margin-top: 2px; }\n", "ui-slop-styles"),
    ];
    assert_cases(&passing, &refused);
    for (file_name, content, expected_tell) in [("inline-svg.css", "svg { margin-top: 2px; }\n", "pixel-nudged icon:"), ("all-trans.css", ".card { transition: all 200ms ease; }\n", "transition-all:")]
    {
        let output = hook_output("claude", &write_payload(file_name, content));
        let reply: Value = serde_json::from_slice(&output.stdout).expect("refused with JSON");
        let reason = reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().expect("refusal text");
        assert!(reason.contains(expected_tell), "{file_name} expected tell {expected_tell} in: {reason}");
    }
}

#[test]
fn timers_handle_zero_casts_and_shared_scope_shadowing() {
    let passing = [
        ("yield_now.py", "import asyncio\nasync def yield_now() -> None:\n    await asyncio.sleep(int(0))\n"),
        ("yield_sync.py", "import time\ndef yield_now() -> None:\n    time.sleep(float(0))\n"),
        ("yield_rs_u64.rs", "use std::time::Duration;\nfn yield_now() { std::thread::sleep(Duration::from_secs(0u64)); }\n"),
        ("watchdog.go", "package net\nimport \"time\"\ntype Watchdog struct{}\nfunc (w *Watchdog) Reset(_ time.Duration) {}\nfunc arm(watchdog *Watchdog) { watchdog.Reset(5 * time.Second) }\n"),
        (
            "hook.go",
            "package net\nimport \"time\"\ntype Hook interface { OnTick(timer *time.Timer) }\ntype Counter struct{}\nfunc (c *Counter) Reset(_ int) {}\nfunc clearCounter(timer *Counter) { timer.Reset(10) }\n",
        ),
        ("wait.go", "package net\nimport \"time\"\nvar delayMs = 100\nfunc waitFor(delayMs int) { time.Sleep(time.Duration(delayMs) * time.Millisecond) }\n"),
        (
            "wait.rs",
            "use std::time::Duration;\nfn wait_for(delay_ms: u64) {\n    let wait_ms = delay_ms;\n    std::thread::sleep(Duration::from_millis(wait_ms));\n    let wait_ms = 100;\n    println!(\"{wait_ms}\");\n}\n",
        ),
        (
            "schedule.rs",
            "use std::time::Duration;\nfn schedule() {\n    let delay_ms = 100;\n    let waiter = |delay_ms: u64| std::thread::sleep(Duration::from_millis(delay_ms));\n    waiter(delay_ms);\n}\n",
        ),
        ("cooldown.gd", "@export\nvar cooldown_seconds: float = 1.5\nfunc wait_turn() -> void:\n\tawait get_tree().create_timer(cooldown_seconds).timeout\n"),
        ("backoff.gd", "var wait_seconds: float = 0.5\nfunc run(next_seconds: float) -> void:\n\tself.wait_seconds = next_seconds\n\tawait get_tree().create_timer(wait_seconds).timeout\n"),
        (
            "scopes.gd",
            "func first() -> void:\n\tvar wait_seconds := 0.5\n\tprint(wait_seconds)\nfunc second(backoff_seconds: float) -> void:\n\tvar wait_seconds = backoff_seconds\n\tawait get_tree().create_timer(wait_seconds).timeout\n",
        ),
        (
            "retry.gd",
            "func retry(attempts: int) -> void:\n\tvar delay_seconds := 0.5\n\tfor attempt in range(attempts):\n\t\tawait get_tree().create_timer(delay_seconds).timeout\n\t\tif attempt < attempts: delay_seconds *= 2.0\n",
        ),
        (
            "signals.py",
            "import threading\ndef wait_until_ready(ready: threading.Event, deadline_seconds: float) -> bool:\n    return ready.wait(timeout=deadline_seconds)\ndef block_forever() -> None:\n    ready = threading.Event()\n    ready.wait()\n",
        ),
        ("delays.py", "import time\nclass Defaults:\n    delay_seconds = 5\ndef pause_all(delays: list[float]) -> None:\n    for delay_seconds in delays:\n        time.sleep(delay_seconds)\n"),
        ("reassigned.py", "import time\ndelay_seconds = 5\ndelay_seconds = read_backoff()\ntime.sleep(delay_seconds)\n"),
    ];
    assert_cases(&passing, &[]);
}

#[test]
fn timers_refuse_constant_sleeps_zero_lookalikes_and_scope_bypasses() {
    let refused = [
        ("cast_bad.py", "import time\ndef wait_now() -> None:\n    time.sleep(int(2))\n", "no-timers"),
        ("cast_float_bad.py", "import asyncio\nasync def wait_now() -> None:\n    await asyncio.sleep(float(1))\n", "no-timers"),
        ("zero_plus_hour.go", "package net\nimport \"time\"\nfunc bad() { time.Sleep(0 + time.Hour) }\n", "no-timers"),
        ("hex_sleep.py", "import time\ndef bad() -> None:\n    time.sleep(0xfa)\n", "no-timers"),
        ("real_reset.go", "package net\nimport \"time\"\nfunc bad() { timer := time.NewTimer(0); defer timer.Stop(); timer.Reset(5 * time.Second); <-timer.C }\n", "no-timers"),
        ("struct_reset.go", "package net\nimport \"time\"\ntype Worker struct { timer *time.Timer }\nfunc (w *Worker) poll() { w.timer.Reset(5 * time.Second) }\n", "no-timers"),
        ("const_sleep.rs", "use std::time::Duration;\nfn bad() { let wait_ms = 100; std::thread::sleep(Duration::from_millis(wait_ms)); }\n", "no-timers"),
        (
            "fn_type_param.rs",
            "use std::time::Duration;\nfn bad() { let delay_ms = 5000; let _cb: Option<fn(delay_ms: u64)> = None; std::thread::sleep(Duration::from_millis(delay_ms)); }\n",
            "no-timers",
        ),
        ("const_gd.gd", "func pause() -> void:\n\tvar wait_seconds := 0.5\n\tawait get_tree().create_timer(wait_seconds).timeout\n", "no-timers"),
        ("inline_export_gd.gd", "@export var speed: float = 10.0\nvar delay_seconds: float = 5.0\nfunc pause() -> void:\n\tawait get_tree().create_timer(delay_seconds).timeout\n", "no-timers"),
        ("onready_gd.gd", "@onready var delay_seconds: float = 1.5\nfunc pause() -> void:\n\tawait get_tree().create_timer(delay_seconds).timeout\n", "no-timers"),
        ("trapped_event.py", "import threading\ndef bad() -> None:\n    ready = threading.Event()\n    ready.wait(timeout=5)\n", "no-timers"),
        ("comp_leak.py", "import time\ndelay_seconds = 5\ndef pause() -> None:\n    _ = [delay_seconds for delay_seconds in [1, 2]]\n    time.sleep(delay_seconds)\n", "no-timers"),
        ("readonly_global.py", "import time\ndelay_seconds = 5\ndef pause() -> None:\n    global delay_seconds\n    time.sleep(delay_seconds)\n", "no-timers"),
        ("class_module_sleep.py", "import time\ndelay_seconds = 5\nclass Policy:\n    delay_seconds = float(\"inf\")\ndef pause() -> None:\n    time.sleep(delay_seconds)\n", "no-timers"),
        (
            "clock_loop_kept.rs",
            "use std::sync::mpsc::Receiver;\nuse std::time::Instant;\nfn drain(receiver: &Receiver<String>, deadline: Instant) {\n    while Instant::now() < deadline {\n        if receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_err() { break; }\n    }\n}\n",
            "no-timers",
        ),
    ];
    assert_cases(&[], &refused);
}

#[test]
fn names_suppressions_hidden_names_loose_types_and_shell_else_fixes() {
    let passing = [
        ("wire_use.rs", "fn read_body(response: WireResponse) -> String {\n    let WireResponse { data: invoice_body } = response;\n    invoice_body\n}\n"),
        ("point.rs", "struct Point(f64, f64);\nfn sum_coords(point: Point) -> f64 { match point { Point(x, y) => x + y } }\n"),
        (
            "point.py",
            "class Point:\n    def __init__(self, x: float, y: float) -> None:\n        self.x = x\n        self.y = y\ndef sum_coords(point: Point) -> float:\n    match point:\n        case Point(x, y):\n            return x + y\n    return 0.0\n",
        ),
        (
            "clear.rs",
            "enum ReadProblem { Denied, Missing }\nfn clear(attempt: Result<(), ReadProblem>) -> Result<(), ReadProblem> {\n    match attempt {\n        Ok(()) => {},\n        Err(ReadProblem::Denied) => return Err(ReadProblem::Denied),\n        Err(ReadProblem::Missing) => {},\n    }\n    Ok(())\n}\n",
        ),
        ("sort_rows.py", "def sort_rows(rows: list[str]) -> list[str]:\n    for row in rows:\n        print(row)\n    return sorted(rows, key=lambda row: row.lower())\n"),
        ("proto_reader.py", "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from google.protobuf.any_pb2 import Any\ndef read_message(payload: \"Any\") -> None:\n    print(payload)\n"),
        ("local_any.py", "class Any:\n    pass\ndef make_one() -> Any:\n    return Any()\n"),
        ("print_word.sh", "#!/usr/bin/env bash\nprefix=\"something\"\nprintf '%s %s\\n' ${prefix} else\necho $((1 + 1)) else\n"),
    ];
    let refused = [
        ("wire_bad.rs", "fn read_body(response: WireResponse) -> String {\n    let WireResponse { body: data } = response;\n    data\n}\n", "no-vague-names"),
        ("solo_x.rs", "fn score(x: f64) -> f64 { x }\n", "no-vague-names"),
        ("solo_x.py", "def score(point: object) -> object:\n    match point:\n        case Solo(x):\n            return x\n    return None\n", "no-vague-names"),
        ("err_wild.rs", "fn clear(attempt: Result<(), i32>) { match attempt { Ok(()) => {}, Err(_) => {} } }\n", "no-suppressions"),
        ("err_guarded_swallow.rs", "fn clear(attempt: Result<(), i32>) { match attempt { Ok(()) => {}, Err(0) => println!(\"zero\"), Err(code) if code != 0 => {}, _ => {} } }\n", "no-suppressions"),
        ("active_lambda.py", "def sort_rows(rows: list[str]) -> None:\n    for row in rows:\n        print(sorted(rows, key=lambda row: row.lower()))\n", "no-hidden-names"),
        ("typing_any.py", "from typing import Any\ndef read_message(payload: \"Any\") -> None:\n    print(payload)\n", "no-loose-types"),
        ("not_type_checking.py", "import typing\nif not typing.TYPE_CHECKING:\n    class Any:\n        pass\ndef load(payload: Any) -> None:\n    print(payload)\n", "no-loose-types"),
        ("multiline_any.py", "from typing import Any\ndef parse(\n    payload: dict[\n        str,\n        Any,\n    ],\n) -> None:\n    print(payload)\n", "no-loose-types"),
        ("alias_any.py", "from typing import Any\ntype Payload = Any\n", "no-loose-types"),
        ("cast_any.py", "from typing import Any, cast\ndef unwrap(raw: object) -> object:\n    return cast(\n        Any,\n        raw,\n    )\n", "no-loose-types"),
        ("cast_kw_any.py", "from typing import Any, cast\ndef unwrap(raw: object) -> object:\n    return cast(val=raw, typ=Any)\n", "no-loose-types"),
        ("real_else.sh", "#!/usr/bin/env bash\nif true; then\n  echo a\nelse\n  echo b\nfi\n", "no-else"),
    ];
    assert_cases(&passing, &refused);
}

#[test]
fn agy_append_claude_cwd_and_codex_patch_holes_are_judged() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("review-holes-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("temp dir exists");
    let existing_any = root.join("existing_any.ts");
    std::fs::write(&existing_any, "export const first: any = 1;\nexport const second: any = 2;\n").expect("writes baseline");
    assert_refused_payload(
        "agy",
        None,
        &json!({ "toolCall": { "name": "write_file", "args": { "Path": existing_any, "Content": "export const third: any = 3;\n", "Append": true } } }).to_string(),
        "no-loose-types",
    );
    assert_passing_payload(
        "agy",
        None,
        &json!({ "toolCall": { "name": "write_file", "args": { "Path": existing_any, "Content": "export const onlyOne: any = 1;\n", "Overwrite": true } } }).to_string(),
    );
    let near_limit = root.join("near_limit.ts");
    let baseline_lines: String = (0..495).map(|index| format!("export const item{index} = {index};\n")).collect();
    std::fs::write(&near_limit, baseline_lines).expect("writes 495-line baseline");
    let appended_lines: String = (0..20).map(|index| format!("export const extra{index} = {index};\n")).collect();
    assert_refused_payload("agy", None, &json!({ "toolCall": { "name": "write_file", "args": { "Path": near_limit, "Content": appended_lines, "Append": true } } }).to_string(), "max-file-lines");
    std::fs::write(root.join("app.ts"), "export function firstCard(cards: string[]): string | undefined {\n  return cards.at(0);\n}\n").expect("writes app.ts");
    std::fs::write(root.join("legacy.ts"), "export const existing: any = 1;\n").expect("writes legacy.ts");
    assert_refused_payload(
        "claude",
        Some(std::path::Path::new("/tmp")),
        &json!({ "cwd": root, "tool_name": "Edit", "tool_input": { "file_path": "app.ts", "old_string": "return cards.at(0);", "new_string": "return cards.at(0)!;" } }).to_string(),
        "no-non-null-assertions",
    );
    assert_passing_payload(
        "claude",
        Some(std::path::Path::new("/tmp")),
        &json!({ "cwd": root, "tool_name": "Write", "tool_input": { "file_path": "legacy.ts", "content": "export const existing: any = 1;\nexport const clean: number = 2;\n" } }).to_string(),
    );
    std::fs::write(root.join("bypass.py"), "\"\"\"\nHEADER\n\"\"\"\n\ndef keep() -> None:\n    pass\n").expect("writes bypass.py");
    let pure_insert_eof = "*** Begin Patch\n*** Update File: bypass.py\n@@ HEADER\n+if ready:\n+    start()\n+else:\n+    stop()\n*** End Patch\n";
    assert_refused_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": pure_insert_eof } }).to_string(), "no-else");
}

#[test]
fn codex_move_blocks_unjudged_and_exempt_laundering() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("review-moves-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("temp dir exists");
    std::fs::write(root.join("notes.txt"), "export const leaked: any = 1;\n").expect("writes notes.txt");
    std::fs::write(root.join("page.html"), "export const leaked: any = 1;\n").expect("writes page.html");
    std::fs::write(root.join("widget.test.tsx"), "export const Card = () => <div className=\"hover:scale-105\">Card</div>;\n").expect("writes widget.test.tsx");
    std::fs::write(root.join("tokens.css"), ".a{font-size:12px}.b{font-size:14px}.c{font-size:16px}.d{font-size:20px}.e{font-size:24px}\n").expect("writes tokens.css");
    std::fs::write(root.join("existing.ts"), "export const leaked: any = 1;\n").expect("writes existing.ts");
    let move_txt = "*** Begin Patch\n*** Update File: notes.txt\n*** Move to: notes.ts\n@@\n export const leaked: any = 1;\n*** End Patch\n";
    assert_refused_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": move_txt } }).to_string(), "no-loose-types");
    let move_html = "*** Begin Patch\n*** Update File: page.html\n*** Move to: app.ts\n@@\n export const leaked: any = 1;\n*** End Patch\n";
    assert_refused_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": move_html } }).to_string(), "no-loose-types");
    let move_test = "*** Begin Patch\n*** Update File: widget.test.tsx\n*** Move to: widget.tsx\n@@\n export const Card = () => <div className=\"hover:scale-105\">Card</div>;\n*** End Patch\n";
    assert_refused_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": move_test } }).to_string(), "ui-slop-styles");
    let move_tokens =
        "*** Begin Patch\n*** Update File: tokens.css\n*** Move to: app.css\n@@\n .a{font-size:12px}.b{font-size:14px}.c{font-size:16px}.d{font-size:20px}.e{font-size:24px}\n*** End Patch\n";
    assert_refused_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": move_tokens } }).to_string(), "ui-font-sizes");
    let move_ts = "*** Begin Patch\n*** Update File: existing.ts\n*** Move to: renamed.ts\n@@\n export const leaked: any = 1;\n*** End Patch\n";
    assert_passing_payload("codex", None, &json!({ "cwd": root, "tool_name": "apply_patch", "tool_input": { "command": move_ts } }).to_string());
}
