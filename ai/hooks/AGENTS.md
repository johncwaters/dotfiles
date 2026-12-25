# Hook invariants

These hooks affect every Claude Code, Codex, and agy session. Preserve fail-open behavior: malformed
payloads, unreadable files, and unavailable decision engines must allow silently.
A guard failure must never wedge a session; catches that allow are intentional.
Fork and web-fetch spawns stay exempt from scope markers and model pinning: the
harness ignores a fork's model argument, and a web-fetch prompt is only a URL and a
question with nothing to fence; `test/enforce-spawn-model.test.mjs` pins the exception.

## Map

| Script | Role | Evidence |
|--------|------|----------|
| `validate-file.mjs` | Syntax, character, instruction-size, and skill-structure judge run by `edit-judge.mjs` | `test/validate-file.test.mjs` |
| `formatter-syntax.mjs` | Dart and Rust syntax read from their formatters; Rust is refused only when no edition parses it, as a file or as an expression another file includes, since neither is known at edit time | `test/validate-file.test.mjs` |
| `skill-lint.mjs` | Skill structure rules, shared by the guard and its CLI over every skill | `test/validate-file.test.mjs` |
| `validate-spec.mjs` | Design graph contract judge `edit-judge.mjs` loads late, so a moved skill cannot take the other judges down | `test/validate-spec.test.mjs` |
| `enforce-spawn-model.mjs` | PreToolUse model and scope guard; denies a Glimmervoid child prompt naming a skill whose SKILL.md holds a child template the session never ran (`guard-workflow.mjs` covers the CLI) | `test/enforce-spawn-model.test.mjs` |
| `guard-workflow.mjs` | PreToolUse workflow gate: foreground long runs, secret reads and irreversible commands (through `irreversible-actions.mjs`), raw commit and push outside /landing (a plain commit concluding a merge passes, since land.ts still withholds it on push), PR and `gh` prose gates, agent Slack sends (MCP or team-review `post`) lacking the `:robot-blue:` opener, and MCP Slack thread replies with or without it, unless the carbon unit dictated or approved that text this turn, self-matching `pkill -f`, spec-first repo edits, and /specifying question rounds | `test/guard-workflow.test.mjs` |
| `coach-unsafe-rm.mjs` | PermissionRequest refusal of every Bash prompt in a bypass-mode subagent: Claude Code asks there only about a risky removal or a command it cannot parse, with no time limit and no allow rule that clears it, and that held an unattended worker until it was closed; elsewhere Claude Code times it out or a carbon unit answers | `test/coach-unsafe-rm.test.mjs` |
| `block-unfinished-stop.mjs` | Stop hook, one transcript pass: blocks a turn ending with uncommitted session edits and no /landing unless a Claude background launch is pending, and once per turn (tracked by its own feedback, since `stop_hook_active` is shared) a reply handing the carbon unit a command it could run | `test/block-unfinished-stop*.test.mjs` |
| `engine-gate.mjs` | Stop hook that reviewing-prs registers from its frontmatter: blocks once a run that stops before launching qa-swarm or a lane agent | `test/engine-gate.test.mjs` |
| `session-transcript.mjs`, `skill-run.mjs` | Shared event stream over Claude, Codex rollout, and agy transcripts for the workflow and Stop gates; guard-workflow loads it only on a call that reads the transcript, since importing TypeScript costs every Bash call | `test/guard-workflow.test.mjs` |
| `check-finding-scope.mjs` | PostToolUse finding anchors | `test/check-finding-scope.test.mjs` |
| `load-agents-md.mjs` | SessionStart and PostToolUse(Read) injection of AGENTS.md files a CLAUDE.md shadows (Claude Code 2.1.287 loads AGENTS.md only when no CLAUDE.md sits between it and the repo root) | `test/load-agents-md.test.mjs` |
| `instruction-files.mjs` | Finds a repo's root and reads its AGENTS.md and CLAUDE.md, bounded and without following links, since a cloned repo can point one at any file or device | `test/load-agents-md.test.mjs`, `test/memory-judge.test.mjs` |
| `report-parked-branches.mjs` | SessionStart commit-ledger report | `test/report-parked-branches.test.mjs` |
| `retro-reminder.mjs` | SessionEnd incident count and nudge; SessionStart unreviewed-retro report | `test/retro-reminder.test.mjs` |
| `growth-rules.mjs` | The else, useEffect, button-label, timer, suppression, comment, name, any, nesting, endless-loop, Rust-safety, file-size, and function-size rules, which bind in every repo so the agents' quality does not depend on where they work | `test/block-*.test.mjs` |
| `memory-judge.mjs` | Refuses a saved note or index line that contradicts the rules, judged by Claude Sonnet, since no pattern can tell; the carbon unit's own words always save, and no answer saves too, because the nightly audit judges it later | `test/memory-judge.test.mjs` |
| `audit-memory.mjs` | Nightly recheck of saved notes that changed or whose rules changed: bad ones move to an archive `restore` undoes, after a second judgement agrees, since one false flag a night would empty the folder in time; the carbon unit's own words and Glimmervoid's shared notes are only reported, at SessionStart | `test/audit-memory.test.mjs` |
| `edit-judge.mjs` | PreToolUse edit guard running every growth rule and both validators in one process, since Node startup is most of a hook's cost | `test/block-*.test.mjs` |
| `note-lint.mjs` | PostToolUse lint notes on the lines an edit changed, advice only because half-finished code must stay writable | `test/note-lint.test.mjs` |
| `run-process-tree.mjs` | Runs Oxlint so that stopping it stops its type checker too, which otherwise outlives a timeout and keeps its memory; it stays in the caller's process group, so cancelling the caller stops it as well | `test/note-lint.test.mjs` |
| `size-scanner.mjs` | File-size scanner and the test and generated paths exempt from size; function size comes from `lint-engines.mjs` at edit time and from the one lint run per tree at the stamp, so it is not measured twice | `test/block-size.test.mjs` |
| `empty-catch.mjs` | Finds empty `catch` blocks and empty promise `.catch` handlers for the suppression scanner | `test/block-suppressions.test.mjs` |
| `name-scanner.mjs`, `unclear-names.mjs` | Vague, shortened, unasserting, and unitless names in JS, TS, Python and Rust; a boolean or duration is read from the syntax tree, or in Python from its annotation, and a name a framework may dictate (an exported literal, an unannotated Python setting) passes | `test/block-vague-names.test.mjs` |
| `pattern-scanner.mjs` | Finds effect hooks, loops with no end condition, risky Rust, double casts, and Python `Any` by their text, and TypeScript `any` in the syntax tree, since JSX prose says "any" too | `test/block-loose-code.test.mjs` |
| `syntax-scanner.mjs` | Parses a file once for every rule that needs its syntax tree, and finds nested ternaries and bodies wrapped whole in one `if` | `test/block-loose-code.test.mjs` |
| `code-lexer.mjs`, `comment-lines.mjs`, `config-comments.mjs` | Finds every comment outside strings, after code included, and exempts the ones a tool reads | `test/block-comments.test.mjs` |
| `syntax-parser.mjs` | Loads the parser with the one added grammar a process asks for, Rust or Go, since a second registration is ignored; without the parser these rules find nothing and the stamp says so | `test/note-lint.test.mjs` |
| `rust-recursion.mjs`, `rust-declarations.mjs`, `rust-shadowing.mjs`, `rust-names.mjs`, `rust-syntax.mjs` | The recursion, naming, and wrapped-body rules read from Rust syntax; a trait method that calls the type's own method of the same name is delegation, so it counts only when the type is declared in the file; a call that several impls could answer is left alone | `test/note-lint.test.mjs`, `test/block-vague-names.test.mjs`, `test/block-loose-code.test.mjs` |
| `rust-else.mjs` | Tells a Rust `else` that runs statements from one that yields a value, since Rust has no ternary | `test/block-else.test.mjs` |
| `judged-code.mjs`, `jsx-prose.mjs` | The one reader every growth rule goes through, since a rule that chose files by extension missed scripts named by a shebang and code inside a page; it picks the language and blanks what is not code | `test/rule-coverage.test.mjs` |
| `dart-functions.mjs`, `dart-scanner.mjs` | Function size, nesting, naming, and button rules for Dart read from its masked text, since no linter here ships the limits; parameters a framework or constructor dictates pass | `test/rule-coverage.test.mjs` |
| `else-scanner.mjs`, `suppression-scanner.mjs`, `button-labels.mjs` | The else, suppression, and button-label scanners; an `else` the language requires, or one that yields a value where there is no ternary, passes | `test/block-else.test.mjs`, `test/block-suppressions.test.mjs`, `test/block-button-labels.test.mjs` |
| `timer-scanner.mjs`, `run-steps.mjs` | Finds timers, constant sleeps, and loops that read the clock, each workflow `run:` step on its own since steps share no shell; a wait passes when its length is computed, since a server's retry-after has no event to await | `test/block-fixed-sleep.test.mjs` |
| `edit-replay.mjs` | Shared Edit and MultiEdit reconstruction | `test/validate-file.test.mjs`, `test/block-comments.test.mjs` |
| `irreversible-actions.mjs` | The one refusal of secret reads, lost work, force pushes, and outward or token-printing commands for Claude, Codex, and agy, subagents included, since Codex has no deny list of its own; credential paths come from `../protected-paths.mjs` | `test/guard-workflow.test.mjs` |
| `shell-commands.mjs` | Splits a shell command into the simple commands it runs, since a regex over the whole text missed redirects, groups, comments, and substitutions and refused quoted prose | `test/guard-workflow.test.mjs` |
| `git-probes.mjs` | The only way a hook starts git, since a repo's own settings name commands that plain reads run; `test/repo-wiring.sh` refuses any other git call | `test/guard-workflow.test.mjs`, `test/block-unfinished-stop.test.mjs` |
| `lazy-import.mjs` | Loads a module late and exits 1 with the error when it cannot load, so a dead guard never reads as an approval; kept out of `hook-io.mjs`, which must stay synchronous | `test/validate-spec.test.mjs` |
| `hook-io.mjs` | Shared payload and decision protocol, and the per-run `$XDG_STATE_HOME/dotfiles/hook-durations.tsv` log (a `started` row with no end row is a killed run) | Guard tests above |
| `agent-payload.mjs` | Maps Codex and agy payloads to Claude's tool names and inputs, and every file-changing call to `fileChangesOf`; a Codex patch is applied by Codex's own matching rules, since any other placement judges a file Codex never writes. The agent comes from the wiring's `--agent=` argument, never the payload shape, which a harness release can change | `test/block-else.test.mjs`, `test/validate-spec.test.mjs`, `test/validate-file.test.mjs` |
| `repo-ownership.mjs` | Owned or foreign for a path, from the profile's `owned-repos.txt`; unknown is foreign | `test/repo-ownership.test.mjs` |
| `diff-growth.mjs` | Net growth per rule from HEAD to the pinned tree, which refuses a review stamp, since a shell write never reaches `edit-judge.mjs` | `test/diff-growth.test.mjs` |
| `lint-growth.mjs` | Lints HEAD and the pinned tree in two temporary checkouts and returns the rules whose count rose, since counting in the live tree would blame a change for old problems; HEAD's linter configs judge both, so a change cannot loosen its own gate; `.eslintignore` is deleted rather than passing `--no-ignore`, which walks the linked ignored folders and ran a session out of memory; owned code is linted whole, so an untouched caller a change breaks is caught, and other repos over the changed files alone, to bound the time; ignored files inside a crate are left out when Rust changed, since HEAD's build script would write through the link into the live checkout; workspace links in `node_modules` are re-pointed at each checkout, or both trees would see the live package | `test/diff-growth.test.mjs` |
| `call-cycles.mjs`, `nested-frames.mjs`, `loop-variables.mjs`, `go-recursion.mjs`, `dart-recursion.mjs`, `recursion-scanner.mjs`, `recursion-scanner.py` | Flags each call that re-enters its own function within one file, and each loop only a successful `try` can end, since no linter in use ships either rule; Go is not judged while writing, since only this scan reads its grammar; the Python one also flags rebound parameters, shadowed names, nested ternaries, and wrapped bodies from the syntax tree, since Ruff has no rule for them and `symtable` treats comprehensions differently from Python 3.12 on | `test/note-lint.test.mjs`, `test/diff-growth.test.mjs` |
| `clippy-engine.mjs` | Runs Clippy offline over each crate the diff touches, with the limits in `ai/lint`; the crate is judged even where the changed file is new, or its old problems would count as added; a crate that does not build, a missing crate download, a timeout, or a file Cargo's dependency files do not show Clippy reading is reported as not judged, since partial Clippy output reads as clean; Rust checkouts sit in the cache home, since Cargo obeys configs in every parent folder and the shared temp folder is open to other accounts; the skill loop's `standard/` leaves Rust out, since build scripts would run outside its sandbox; lints are forced, since a repo's flags and attributes could lower plain ones; each tree builds apart, or Cargo replays one tree's warnings for the other | `test/diff-growth.test.mjs` |
| `engine-process.mjs` | Runs one linter and turns output it cannot read into a not-judged note, so a broken tool never passes as clean | `test/diff-growth.test.mjs` |
| `lint-engines.mjs` | Runs Oxlint, Biome, Ruff, ty, the recursion scan, ShellCheck, and Clippy, the last two at the stamp alone because a long script or a cold build takes seconds; ShellCheck codes that need the files a script sources are off, and leaked `any` is judged only in files whose imports and names the compiler resolves, before and after the change, since both would refuse correct code; `ai/lint` holds the limits and rule lists outside every repo, as data, so no repo config loosens them and the skill loop can tighten them; Ruff and ty run mise's global install directly, since a shim reads repo mise config and its errors would read as invalid Python; the Python-module fallback starts without the working directory on `sys.path`, or a repo's own `ruff.py` would run | `test/diff-growth.test.mjs` |

Every hook in `ai/settings.base.json` binds every agent unless `test/repo-wiring.sh` lists it Claude-only,
so it is also wired in `ai/codex-hooks.base.json` and `ai/agy-hooks.base.json` on the same events and tools, with its `--agent=`. Profile-only hooks and their evidence belong in
`profiles/<name>/hooks/`, with wiring in that profile's `settings.overlay.json`,
`codex-hooks.json` and `agy-hooks.json`, so shared hooks cannot import another profile's policy.
`ai/test.sh` pins the installed paths; shared event wiring lives in `ai/settings.base.json`.

## Validator invariants

- Keep decisions in PreToolUse because PostToolUse cannot undo written bytes.
- Keep source ASCII and character detection numeric; earlier edits introduced literal NUL/control bytes.
- Keep validation synchronous and limited to Node built-ins and shared hook helpers because it runs on every write.
- Gate syntax with formatters, never lint or type checks, so valid code remains writable (function size excepted, since a finished oversized function is costly to undo); diagnostic harvesting must never overturn a denial.
- Compile workflow bodies without calling them: top-level returns are legal there, and textual wrappers can be escaped by the body's brackets.
- Preserve real basenames for parser input because names such as `tsconfig.json` select JSONC parsing.
- Deny instruction-file growth rather than size so oversized files can shrink; nested instructions load on demand and stay uncapped.
- Deny only skill writes that add lint violations, so unmigrated skills stay editable one fix at a time.

`test/validate-file.test.mjs` pins parser discovery and payload contracts. After validator changes,
exercise available real parsers with valid and invalid JSON, TypeScript, Python, and commented
`tsconfig.json` so unavailable engines cannot hide a broken gate.
