import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { lintFindings } from "../lint-engines.mjs";
import { removeAll, runGrowthRule } from "./harness.mjs";

const folder = fs.mkdtempSync(path.join(os.tmpdir(), "rule-coverage-"));
after(() => removeAll());
after(() => fs.rmSync(folder, { recursive: true, force: true }));

function denialOf(title, toolName, toolInput) {
  const hookProcess = runGrowthRule(title, { tool_name: toolName, tool_input: toolInput });
  assert.equal(hookProcess.status, 0);
  return hookProcess.stdout === "" ? null : JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecisionReason;
}

function isWriteDenied(title, filePath, content) {
  return denialOf(title, "Write", { file_path: path.join(folder, filePath), content }) !== null;
}

const situations = [
  {
    title: "No-comments guard",
    denied: [
      [".github/workflows/a.yml", "jobs: {} # runs nightly"],
      ["a.toml", "# the port\nport = 1"],
      [".gitignore", "dist\n# caches\n.cache"],
      [".dockerignore", "# caches\n.cache"],
      ["Dockerfile", "# build stage\nFROM node:24"],
      ["Makefile", "# builds\nall:\n\tmake deck"],
      ["tsconfig.json", "{\n  // strict on purpose\n  \"strict\": true\n}"],
      ["a.scss", "// spacing\na { b: c; }"],
      ["card.vue", "<template>\n  <!-- the header -->\n  <p/>\n</template>"],
      ["card.vue", "<style lang=\"scss\">\n// spacing\na { b: c; }\n</style>"],
      ["card.vue", "<style>\n/* spacing */\na { b: c; }\n</style>"],
      ["page.astro", "---\nconst isPaid = true;\n---\n{/* the header */}\n<p/>"],
      ["a.yml", "steps:\n  - run: |\n      make\n    # notes\n  - run: deck"],
      ["Dockerfile", "RUN cat <<EOF > a.md\n# heading\nEOF\n# build stage"],
    ],
    allowed: [
      ["a.yml", "# yaml-language-server: $schema=https://a.dev/b.json\nrun: |\n  # notes\n  make\ncolor: \"#fff\"\nurl: http://a.dev/#top"],
      [".github/workflows/a.yml", `steps:\n  - uses: actions/checkout@${"a1".repeat(20)} # v4.1.2`],
      ["a.toml", "color = \"# not one\"\nhelp = \"\"\"\n# heading\n\"\"\""],
      ["Dockerfile", "# syntax=docker/dockerfile:1\nFROM node:24\nRUN echo \"# heading\" > a.md"],
      ["Makefile", "build: deck ## Build the deck\n\tmake deck"],
      ["tsconfig.json", "{ \"include\": [\"src/**/*.ts\", \"http://a.dev\"] }"],
      ["a.scss", "a { background: url(//a.dev/b.png); }"],
      ["a.yml", "script:\n  - |\n    # heading\n    make deck\nargs:\n  - - >-\n      # heading"],
      ["a.yml", "run: |\r\n  # notes\r\n  make\r\n"],
      ["a.yml", "about: \"Lists each\n  member's #me channel.\"\nnote:\n  'It''s\n  #one line'"],
      [".gitignore", "\\#deck\ndeck#1\n *#"],
      [".gcloudignore", ".git\n#!include:.gitignore"],
      [".env.example", "# where the deck lives\nDECK_URL="],
      ["chart.yaml", "version: 1.2.3 # x-release-please-version"],
      ["Makefile", "##@ Development\nall:\n\tmake deck"],
      ["renovate.json5", "{ paths: ['apps/**', 'it\\'s // one'], isOn: true }"],
      ["Dockerfile", "# syntax = docker/dockerfile:1\n# escape = `\nFROM node:24\nCOPY <<EOF a.md\r\n# heading\r\nEOF\r\n"],
      ["mail.html", "<!--[if !mso]><!-->\n<p>a</p>\n<!--<![endif]-->\n<!--[if !mso]> <!-- -->\n<p>a</p>\n<!-- <![endif]-->"],
      ["card.vue", "<style lang=\"scss\">\na { background: url(//a.dev/b.png); }\n</style>"],
      ["page.html", "<!--[if mso]><p>a</p><![endif]-->\n<!--app-html-->\n<script>\nconst mark = \"<!-- a b -->\";\n</script>"],
    ],
  },
  {
    title: "Dart function guard",
    denied: [
      ["a.dart", `void run() {\n${"  step();\n".repeat(61)}}`],
      ["a.dart", "void run(int a1, int b1, int c1, {int? d1, int? e1, int? f1}) {}"],
      ["a.dart", "void run() {\n  for (final row in rows) {\n    if (row.isPaid) {\n      while (row.isOpen) {\n        if (row.isLate) {\n          if (row.isDue) {\n            step();\n          }\n        }\n      }\n    }\n  }\n}"],
      ["a.dart", `bool isKnown(String word) => ${Array(17).fill("word == 'a'").join(" || ")};`],
      ["a.dart", `Widget get body {\n${"  step();\n".repeat(61)}}`],
      ["a.dart", `bool get isKnown => ${Array(17).fill("word == 'a'").join(" || ")};`],
    ],
    allowed: [
      ["a.dart", "class Deck {\n  const Deck({required this.a1, this.b1, this.c1, this.d1, this.e1, this.f1});\n}"],
      ["a.dart", "class Page extends Base {\n  @override\n  void paint(int a1, int b1, int c1, int d1, int e1, int f1) {}\n}"],
      ["a.g.dart", `void run() {\n${"  step();\n".repeat(61)}}`],
      ["a.dart", "Widget build(BuildContext context) {\n  return Column(children: [Row(children: [Card(child: Text('a'))])]);\n}"],
    ],
  },
  {
    title: "No-nesting guard",
    denied: [
      ["a.dart", "final label = isPaid ? 'paid' : isLate ? 'late' : 'due';"],
      ["a.dart", "void run() {\n  if (isReady) {\n    load();\n    start();\n    report();\n  }\n}"],
      ["a.dart", "Deck get deck {\n  if (isReady) {\n    load();\n    start();\n    report();\n  }\n}"],
    ],
    allowed: [
      ["a.dart", "final deck = Deck(name: isPaid ? 'a' : 'b', size: isBig ? 1 : 2);\nString? title;"],
      ["a.dart", "void run() {\n  if (!isReady) return;\n  load();\n}"],
      ["a.dart", "final brush = Paint()\n  ..color = isOn ? red : blue\n  ..strokeWidth = isBig ? 2 : 1;"],
      ["a.dart", "final sizes = [if (isOn) isBig ? 1 : 2 else isLow ? 3 : 4];"],
      ["a.dart", "void run() {\n  if (card case final Card found when found.isOpen) {\n    load(found);\n    start(found);\n    report(found);\n  }\n}"],
    ],
  },
  {
    title: "Naming guard",
    denied: [["a.ts", "class Deck {\n  data = 1;\n}"], ["a.dart", "final data = load();"], ["a.dart", "void run(bool paid) {}"], ["a.dart", "const int timeout = 500;"], ["a.dart", "rows.map((r) => r.id);"]],
    allowed: [["a.ts", "class Deck {\n  cards = 1;\n}"], ["a.dart", "for (var i = 0; i < rows.length; i++) {\n  step(rows[i]);\n}\nfinal timeout = Duration(seconds: 1);\nfinal bool isPaid = true;"], ["a.dart", "typedef Toggle = void Function(bool selected);\nfinal void Function(bool selected) onPicked;"], ["a.dart", "class Key {\n  @override\n  void run(bool paid) {}\n}"]],
  },
  {
    title: "Button-label guard",
    denied: [["a.dart", "final save = TextButton(onPressed: run, child: Text(isSaving ? 'Saving' : 'Save'));"], ["a.dart", "final open = FilledButton(onPressed: run, child: Text('Open ${rows.length}'));"], ["a.dart", "final open = ActionChip(onPressed: run, label: Text('Open ${rows.length}'));"]],
    allowed: [["a.dart", "final save = TextButton(onPressed: isSaving ? null : run, child: const Text('Save'));"]],
  },
  {
    title: "No-else guard",
    denied: [
      ["deploy", "#!/usr/bin/env -S npx tsx\nif (ready) { start(); } else { stop(); }"],
      [".zprofile", "if ready; then\n  start\nelse\n  stop\nfi"],
      ["page.html", "<script data-type=\"chart\">\nif (ready) { start(); } else { stop(); }\n</script\n>"],
      ["a.kt", "fun run() {\n  if (ready) start() else stop()\n}"],
      ["a.kt", "val price = if (isPaid) 0 else if (isDue) 5 else 9"],
      ["deploy", "#!/usr/bin/env bash\nif ready; then\n  start\nelse\n  stop\nfi"],
      ["deploy", "#!/usr/bin/env -S uv run --script\nif ready:\n    start()\nelse:\n    stop()"],
      ["bashrc", "if ready; then\n  start\nelse\n  stop\nfi"],
      ["page.html", "<script>\nif (ready) { start(); } else { stop(); }\n</script>"],
      ["card.svelte", "<script>\nif (ready) { start(); } else { stop(); }\n</script>"],
      ["game.gd", "if ready:\n\tstart()\nelse:\n\tstop()"],
      ["a.kt", "if (ready) {\n  start()\n} else {\n  stop()\n}"],
      ["a.dart", "if (ready) {\n  start();\n} else {\n  stop();\n}"],
    ],
    allowed: [
      ["page.html", "<!-- @generated by docs, DO NOT EDIT -->\n<script>\nif (ready) { start(); } else { stop(); }\n</script>"],
      ["page.html", "<script>\n{% if ready %}\nstart(\"{{ deck.id }}\");\n{% else %}\nstop();\n{% endif %}\n{{ else }}\n</script>"],
      ["page.html", "<script type=\"text/babel\">\nconst help = <p>Save it or else it's gone</p>;\n</script>"],
      ["card.vue", "<script setup lang=\"tsx\">\nconst help = <p>Save it or else it's gone</p>;\n</script>"],
      ["a.kt", "val price = if (isPaid) {\n  free()\n} else {\n  due()\n}\nreturn if (isPaid)\n  free()\nelse\n  due()"],
      ["a.kt", "val gain = delta?.let { if (it.points) it.change else it.percent }\nval mode = base or\n  if (night) 1 else 2"],
      ["a.scala", "def price(isPaid: Boolean) = if (isPaid) {\n  free\n} else {\n  due\n}"],
      ["notes", "if ready\nelse stop"],
      ["page.html", "<p>if not, or else</p>\n<script type=\"application/json\">{\"a\": \"else\"}</script>"],
      ["a.tsx", "const help = <p>Save it // or else it's gone</p>;"],
      ["a.ts", "const branchWord = /\\belse\\b/;"],
      ["a.swift", "guard let deck = load() else {\n  return\n}"],
      ["a.kt", "val label = when {\n  isPaid -> \"paid\"\n  else -> \"due\"\n}\nval price = if (isPaid) 0 else 5"],
      ["a.dart", "final rows = [if (isPaid) Paid() else Due()];"],
      ["a.c", "#if DEBUG\nstart();\n#else\nstop();\n#endif"],
    ],
  },
  {
    title: "Endless-loop guard",
    denied: [["a.ts", "while (1) step();"], ["a.ts", "while (!false) step();"], ["a.rs", "fn run() { while true { step(); } }"], ["a.go", "func run() { for { step() } }"], ["a.py", "for turn in itertools.count():\n    step()"], ["deploy", "#!/bin/bash\nwhile true; do step; done"]],
    allowed: [["a.go", "func run() { for { select { case <-done: return } } }"], ["a.py", "for turn, row in zip(itertools.count(), rows):\n    step(row)"]],
  },
  {
    title: "No-any guard",
    denied: [["a.ts", "const deck = load() as unknown as Deck;"], ["a.js", "/** @type {any} */\nexport const deck = load();"], ["a.dart", "dynamic deck = load();"], ["a.dart", "void run(int size, {required dynamic deck}) {}"], ["a.dart", "final dynamic deck = load();"], ["a.dart", "void run(int size, dynamic deck) {}"]],
    allowed: [["a.ts", "const deck: unknown = load();\nconst help = 'as unknown as Deck';"], ["a.js", "/** @type {Deck} */\nexport const deck = load();"], ["a.dart", "Map<String, dynamic> row = load();"]],
  },
  {
    title: "No-timer guard",
    denied: [["page.html", "<script>\nsetTimeout(start, 500);\n</script>"], ["a.test.ts", "cy.wait(500);"], ["a.kt", "Thread.sleep(500)"], ["a.swift", "Thread.sleep(forTimeInterval: 1)"],
      [".github/workflows/a.yml", "steps:\n  - run: sleep 5"],
      [".github/workflows/a.yml", "steps:\n  - name: Wait\n    run: \"make deck && sleep 5\""],
      ["action.yaml", "runs:\n  steps:\n    - run: |\r\n        make deck\r\n        until ready; do sleep 2; done\r\n      shell: bash"],
      ["a.rb", "sleep 5 if waiting?"], ["a.rb", "SETTLE_SECONDS = 2\ndecks.each { sleep(SETTLE_SECONDS) }"], ["a.rb", "Kernel.sleep 5.seconds"],
      ["a.yml", "- { name: Wait, run: sleep 5 }"], ["a.yml", "- \"run\": &wait sleep 5"], ["a.yml", "- run: make deck &&\n    sleep 5"], ["a.yml", "- run: \"sleep 5\" # x-release-please-version"],
      ["a.yml", "- run: \"echo \\\"Couldn't find deck\\\"\"\n- run: sleep 5\n- run: echo 'done'"]],
    allowed: [[".github/workflows/a.yml", "steps:\n  - name: sleep 5\n    with:\n      script: |\n        sleep 5\n    run: |\n      sleep \"$retry_after\"\n      echo 'sleep 5'\ndefaults:\n  run:\n    shell: bash"],
      ["a.yml", "- run: >-\n    docker run --name keep alpine\n    sleep 3600\n- run: |\n    docker run alpine \\\n      sleep 3600\n- run: \"echo \\\"not ready; sleep 5 seconds\\\"\""],
      ["a.yml", "jobs:\n  run:\n    steps:\n      - run: DELAY=5 ./deck\n      - run: sleep \"$DELAY\""],
      ["a.sh", "DELAY=1\nuntil ready; do\n  sleep \"$DELAY\"\n  DELAY=$((DELAY * 2))\ndone"],
      ["a.rb", "def pause(tries = 3, sleep = 0.5)\nsleep *= 2\nsleep(sleep) if sleep > 0\nsleep [1,\n  retry_after].max\nThread.new { sleep 0 }\nsleep 0\r\nspawn(*%w[sleep 5])\nmatch(/sleep 5/)\n__END__\nsleep 5"],
      ["a.rb", "sleep retry_after\nsleep(rand(5))\nsleep\nqueue.sleep 5\ndef sleep(seconds)\nend\nputs 'sleep 5'"],
      ["a.test.ts", "cy.wait('@deck');"], ["page.html", "<pre>setTimeout(start, 500);</pre>"]],
  },
  {
    title: "Suppression guard",
    denied: [["a.test.ts", "test.todo('ships');"], ["a.rs", "#[expect(dead_code)]\nfn run() {}"], ["a.rs", "#[cfg_attr(test, allow(dead_code))]\nfn run() {}"], ["a.rs", "#[test]\n#[ignore]\nfn runs() {}"], ["a_test.dart", "test('ships', run, skip: true);"], ["a.dart", "try { run(); } on StateError {}"], ["a.kt", "try { run() } catch (error: Exception) {}"], ["a.py", "with contextlib.suppress(Exception):\n    run()"]],
    allowed: [["a.py", "with contextlib.suppress(FileNotFoundError):\n    run()"], ["test_page.py", "def page(size: int, skip: int = 0) -> None:\n    pass"], ["a.ts", "const directive = '@ts-ignore';"]],
  },
  {
    title: "Rust safety guard",
    denied: [["a.rs", "let kept = ManuallyDrop::new(deck);"], ["a.rs", "let name: &'static str = title.leak();"]],
    allowed: [["a.rs", "let name = leak_report.title();"]],
  },
];

for (const { title, denied, allowed } of situations) {
  test(`${title} judges the same code the same way in every kind of file`, () => {
    for (const [filePath, content] of denied) assert.equal(isWriteDenied(title, filePath, content), true, `${filePath}: ${content}`);
    for (const [filePath, content] of allowed) assert.equal(isWriteDenied(title, filePath, content), false, `${filePath}: ${content}`);
  });
}

test("an edit inside a script without an extension is judged by the shebang on disk", () => {
  const scriptPath = path.join(folder, "converge");
  fs.writeFileSync(scriptPath, "#!/usr/bin/env bash\nif ready; then\n  start\nfi\n");
  const reason = denialOf("No-else guard", "Edit", { file_path: scriptPath, old_string: "  start\nfi", new_string: "  start\nelse\n  stop\nfi" });
  assert.match(reason, /No-else guard blocked this write to converge/);
});

test("a denial in a component quotes the line the call supplied", () => {
  const reason = denialOf("No-else guard", "Write", { file_path: path.join(folder, "card.vue"), content: "<script>if (ready) { start(); } else { stop(); }</script>" });
  assert.match(reason, /\} else \{ stop\(\); \}/);
});

test("the stamp's linters judge scripts without an extension and the forms no edit rule sees", () => {
  const refusedRulesByFile = {
    "converge": ["#!/usr/bin/env bash\necho $1\n", ["SC2086"]],
    "sync-deck": ["#!/usr/bin/env python3\ndef run(is_paid: bool) -> None:\n    if is_paid:\n        print(1)\n        print(2)\n        print(3)\n", ["house(no-wrapped-body)"]],
    "swallow.py": ["try:\n    print(1)\nexcept ValueError:\n    pass\n", ["S110"]],
    "shadow.py": ["def run(list: str, id: int) -> str:\n    return list * id\n", ["A002"]],
    "loop.ts": ["export function run(rows: string[]): void {\n  for (let row of rows) {\n    row = row.trim();\n  }\n}\n", ["house(no-loop-variable-reassign)"]],
    "swap.ts": ["export function spans(pairs: [number, number][]): number[] {\n  const widths: number[] = [];\n  for (let [low, high] of pairs) {\n    if (low > high) [low, high] = [high, low];\n    widths.push(high - low);\n  }\n  return widths;\n}\n", ["house(no-loop-variable-reassign)"]],
    "pages.ts": ["export function pages(text: string): string[] {\n  const parts: string[] = [];\n  for (let offset = 0; offset < text.length; ) {\n    parts.push(text.slice(offset, offset + 9));\n    offset += 9;\n  }\n  return parts;\n}\n", []],
    "rows.py": ["def numbers(rows: list[str]) -> list[int]:\n    parsed: list[int] = []\n    for row in rows:\n        try:\n            parsed.append(int(row))\n        except ValueError:\n            continue\n    return parsed\n", []],
    "imported.py": ["from os import open\n\nopen(\"a\", 0)\nprint(sorted([[1]], key=lambda list: len(list)))\n", ["A004", "A006"]],
    "card.vue": ["<script setup lang=\"ts\">\nconst run = (callback: Function): void => { callback(); };\nrun(() => 1);\n</script>\n", ["typescript(no-unsafe-function-type)"]],
    "callback.ts": ["export const run = (callback: Function): void => { callback(); };\n", ["typescript(no-unsafe-function-type)"]],
    "sum.ts": ["export function sum(rows: string[]): number {\n  let total = 0;\n  for (const row of rows) {\n    total += row.length;\n  }\n  return total;\n}\n", []],
    "guarded.py": ["def run(is_paid: bool) -> None:\n    if not is_paid:\n        return\n    print(1)\n\n\nif __name__ == \"__main__\":\n    run(True)\n", []],
  };
  const root = fs.mkdtempSync(path.join(folder, "linted-"));
  for (const [filePath, [content]] of Object.entries(refusedRulesByFile)) fs.writeFileSync(path.join(root, filePath), content);
  const { findings, unjudged } = lintFindings({ root, files: Object.keys(refusedRulesByFile), timeoutMs: 60000 });
  assert.deepEqual(unjudged, []);
  for (const [filePath, [, expectedRules]] of Object.entries(refusedRulesByFile)) {
    assert.deepEqual([...new Set(findings.filter((finding) => finding.path === filePath).map(({ rule }) => rule))], expectedRules, filePath);
  }
});
