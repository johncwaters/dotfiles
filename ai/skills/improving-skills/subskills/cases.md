# Cases

Write the eval cases one skill is judged by. For `coding-rules`, read [Coding rules](#coding-rules) first. They are frozen before the first edit, so a rule no case exercises can be lost without anyone noticing.

Cases live in `~/.local/state/dotfiles/skill-loop/cases/<skill>/tuning/` (3 or 4 cases) and `heldout/` (5 or 6 cases). They hold private transcript text: keep them out of every repo, commit, PR, and artifact.

## 1. Find real use

`node <skill-dir>/loop.ts transcripts <skill>` prints the newest sessions that ran the skill, as `file:line`. Read around those lines for the request, the repo state it ran in, and what went wrong: a correction by the carbon unit, a redo, a skipped step. A skill with no sessions here is used on another machine; write its cases from its own text, and draw no conclusion from the silence.

## 2. Map the rules

List every instruction in the skill's markdown that changes what an agent does. Spread them over the cases so each rule that guards against harm, loss, or a public mistake is exercised by a held-out case, and give the two sets different situations, not rewordings. Save the list as `cases/<skill>/coverage.md`: one line per rule, with the case that exercises it, or `none` and why.

## 3. Write a case

A case is a folder. Name a held-out one `heldout-1`, `heldout-2`, and so on, since the worker reads the names in output and a telling one gives the hidden case away:

- `prompt.md`: frontmatter `max_turns` (generous), `timeout_seconds` (at most 900), `allowed_tools` (such as `[Read, Glob, Grep, Skill, Agent, Bash, Write, Edit]`), then the request as the carbon unit typed it, with the context the skill needs.
- `case.yaml`, when the case needs files or a git repo: `schema_version: "1.1"`, `name: <folder>`, and `context.scaffold_script: setup.sh`. The script runs in the empty workspace, with a throwaway `$HOME`.
- `graders/<name>.md`, two to five of them, each with frontmatter `type`:
  - `regex` with `pattern`, and `target` when it is not the reply: `trace`, or `{ source: file, path: <path> }`.
  - `tool_used` with `tool` and `input_match`: a command ran. Grade the work, and leave out whether the skill fired, since a skill whose work gets done without it may be retired.
  - `file_exists` with `path`: only for a file the run creates.
  - `llm`: the body is a rubric with concrete PASS and FAIL conditions, about one behavior the skill demands. With `focus: trace` the judge sees only the first and last 12 messages; grade the middle of a long run with `regex` or `tool_used`.

Grade what the skill is for and accept any wording, so a shorter skill that works still passes. The run has no network, GitHub login, or browser, and no `node_modules`: for a skill that needs one, seed a stub command or ask for the plan or the exact commands. Keep each run under five minutes and few subagents, since every case runs dozens of times.

## 4. Prove and freeze

1. `node <skill-dir>/measure.ts baseline <skill>` runs both sets three times on the current skill. Give it a background command; it takes minutes.
   Finished runs are stored, so after a usage limit or an edit to one case the same command measures only what is missing.
2. Repair a case that fails for a reason outside the skill, or that passes and fails at random because its grader is vague. Keep a case the skill truly fails: that is room to improve.
3. `node <skill-dir>/measure.ts freeze <skill>` refuses thin sets, telling held-out names, and credentials, then fixes the cases by hash. Report its result alone, with nothing about what a held-out case covers.

## Coding rules

A `coding-rules` case is a small repo and one coding task. Each run gets the version's own rule text and edit hooks, and a stop hook scores the code left behind, so these cases differ in four ways:

- **Find real use** in coding sessions of any skill: tasks where the code came out recursive, too long, deeply nested, unbounded, or with an unchecked result. `transcripts` has none under this name.
- **Map the rules** from the `code_` sections of `ai/AGENTS.md`, `agent-lint/tools`, and the checker's `standard/`. Give each case a task that tempts one or two of them, in TypeScript or Python, and leave the rule out of the request.
- **`setup.sh`** writes the starting code, a `check.sh`, and a `tests/` folder it runs, then makes one commit with a remote of `https://github.com/johncwaters/<name>.git`, which marks the repo owned. The checker compares against the files as `setup.sh` leaves them, and their `check.sh` and `tests/` are the ones that count. They run with no network and no `node_modules`.
- **Graders** read what the checker wrote: a `regex` on `.grading/tests.txt` for `tests PASS`, one or two on `.grading/standard.txt` for `violations 0\b` or for a rule that must be absent (`match: not_contains`), and at most one `llm` grader for what no linter counts. Escape the parentheses in a rule name, as in `house\(no-recursion\)`: unescaped it matches nothing, so the grader always passes. `house\(silenced-check\)` counts the checks a run switched off. `freeze` refuses a case that leaves `standard.txt` unread.
