# Hook invariants

These hooks affect every Claude Code, Codex, agy, and pi session. Preserve fail-open behavior: malformed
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
| `pr-body.mjs` | The PR bodies and agent replies a Bash command sends (`gh pr create`/`edit`/`comment`, `gh api` pulls and review-comment replies, inline, file, heredoc, or stdin), their reader word count, and the budget the repo template states (else 150); `irreversible-actions.mjs` refuses a PR body over it for every agent and subagent, since #6947 shipped 1703 words against a 150-word template | `test/guard-workflow.test.mjs`; a footered agent reply over 60 reader words is refused too, since a reply is a turn in a conversation with a teammate; `guard-workflow.mjs` refuses a `:robot-blue:` PR post with a number outside its links, since numbers in the post were how mechanism crowded out the why; and refuses any agent post answering a carbon unit (a reply or edit in a thread holding their comment, or a post mentioning, quoting or linking them) until they approve its text, shown under their quoted comment, since that reply is the review's human touch point |
| `coach-unsafe-rm.mjs` | PermissionRequest refusal of every Bash prompt in a bypass-mode subagent: Claude Code asks there only about a risky removal or a command it cannot parse, with no time limit and no allow rule that clears it, and that held an unattended worker until it was closed; elsewhere Claude Code times it out or a carbon unit answers | `test/coach-unsafe-rm.test.mjs` |
| `block-unfinished-stop.mjs` | Stop hook, one transcript pass: blocks a turn ending with uncommitted session edits and no /landing unless a Claude background launch is pending, and once per turn (tracked by its own feedback, since `stop_hook_active` is shared) a reply handing the carbon unit a command it could run | `test/block-unfinished-stop*.test.mjs` |
| `engine-gate.mjs` | Stop hook that reviewing-prs registers from its frontmatter: blocks once a run that stops before launching qa-swarm or a lane agent | `test/engine-gate.test.mjs` |
| `session-transcript.mjs`, `skill-run.mjs` | Shared event stream over Claude, Codex rollout, agy, and pi transcripts for the workflow and Stop gates; guard-workflow loads it only on a call that reads the transcript, since importing TypeScript costs every Bash call | `test/guard-workflow.test.mjs` |
| `check-finding-scope.mjs` | PostToolUse finding anchors | `test/check-finding-scope.test.mjs` |
| `load-agents-md.mjs` | SessionStart and PostToolUse(Read) injection of AGENTS.md files a CLAUDE.md shadows (Claude Code 2.1.287 loads AGENTS.md only when no CLAUDE.md sits between it and the repo root) | `test/load-agents-md.test.mjs` |
| `instruction-files.mjs` | Finds a repo's root and reads its AGENTS.md and CLAUDE.md, bounded and without following links, since a cloned repo can point one at any file or device | `test/load-agents-md.test.mjs`, `test/memory-judge.test.mjs` |
| `report-parked-branches.mjs` | SessionStart commit-ledger report | `test/report-parked-branches.test.mjs` |
| `retro-reminder.mjs` | SessionEnd incident count and nudge; SessionStart unreviewed-retro report | `test/retro-reminder.test.mjs` |
| `memory-judge.mjs` | Refuses a saved note or index line that contradicts the rules, judged by Claude Sonnet, since no pattern can tell; the carbon unit's own words always save, and no answer saves too, because the nightly audit judges it later | `test/memory-judge.test.mjs` |
| `audit-memory.mjs` | Nightly recheck of saved notes that changed or whose rules changed: bad ones move to an archive `restore` undoes, after a second judgement agrees, since one false flag a night would empty the folder in time; the carbon unit's own words and Glimmervoid's shared notes are only reported, at SessionStart | `test/audit-memory.test.mjs` |
| `edit-judge.mjs` | PreToolUse edit guard running the file validators, the spec judge, and the memory judge in one process, since Node startup is most of a hook's cost; the coding rules are `agent-lint`'s, with their invariants in `../../agent-lint/AGENTS.md` | `test/validate-file.test.mjs`, `test/memory-judge.test.mjs` |
| `edit-replay.mjs` | Shared Edit and MultiEdit reconstruction | `test/validate-file.test.mjs`, `test/validate-spec.test.mjs` |
| `irreversible-actions.mjs` | The one refusal of secret reads, lost work, force pushes, and outward or token-printing commands for Claude, Codex, agy, and pi, subagents included, since Codex has no deny list of its own; credential paths come from `../protected-paths.mjs` | `test/guard-workflow.test.mjs` |
| `shell-commands.mjs` | Splits a shell command into the simple commands it runs, since a regex over the whole text missed redirects, groups, comments, and substitutions and refused quoted prose | `test/guard-workflow.test.mjs` |
| `edited-file-words.mjs` | Files a tee, sed, perl or ruby call edits; a plain in-place sed with a quoted `;` gets its own reading, since the shared capture stops there | `test/guard-workflow.test.mjs` |
| `git-probes.mjs` | The only way a hook starts git, since a repo's own settings name commands that plain reads run; `test/repo-wiring.sh` refuses any other git call | `test/guard-workflow.test.mjs`, `test/block-unfinished-stop.test.mjs` |
| `lazy-import.mjs` | Loads a module late and exits 1 with the error when it cannot load, so a dead guard never reads as an approval; kept out of `hook-io.mjs`, which must stay synchronous | `test/validate-spec.test.mjs` |
| `hook-io.mjs` | Shared payload and decision protocol, and the per-run `$XDG_STATE_HOME/dotfiles/hook-durations.tsv` log (a `started` row with no end row is a killed run) | Guard tests above |
| `agent-payload.mjs` | Maps Codex, agy, and pi calls to Claude's tool names and inputs, and every file-changing call to `fileChangesOf`; a Codex patch is applied by Codex's own matching rules, since any other placement judges a file Codex never writes. The agent comes from the wiring's `--agent=` argument, never the payload shape, which a harness release can change | `test/block-loose-code.test.mjs`, `test/validate-spec.test.mjs`, `test/validate-file.test.mjs` |
| `repo-ownership.mjs` | Owned or foreign for a path, from the profile's `owned-repos.txt`; unknown is foreign | `test/repo-ownership.test.mjs` |

Every hook in `ai/settings.base.json` binds every agent unless `test/repo-wiring.sh` lists it Claude-only,
so it is also wired in `ai/codex-hooks.base.json` and `ai/agy-hooks.base.json` on the same events and tools, with its `--agent=`. pi needs no wiring: `../pi/hook-bridge.mjs` runs what `~/.claude/settings.json` wires. Profile-only hooks and their evidence belong in
`profiles/<name>/hooks/`, with wiring in that profile's `settings.overlay.json`,
`codex-hooks.json` and `agy-hooks.json`, so shared hooks cannot import another profile's policy.
`ai/test.sh` pins the installed paths; shared event wiring lives in `ai/settings.base.json`.

## Validator invariants

- Keep decisions in PreToolUse because PostToolUse cannot undo written bytes.
- Keep source ASCII and character detection numeric; earlier edits introduced literal NUL/control bytes.
- Keep validation synchronous and limited to Node built-ins and shared hook helpers because it runs on every write.
- Gate syntax with formatters, never lint or type checks, so valid code remains writable (`agent-lint` alone refuses for a coding rule); diagnostic harvesting must never overturn a denial.
- Compile workflow bodies without calling them: top-level returns are legal there, and textual wrappers can be escaped by the body's brackets.
- Preserve real basenames for parser input because names such as `tsconfig.json` select JSONC parsing.

`test/validate-file.test.mjs` pins parser discovery and payload contracts. After validator changes,
exercise available real parsers with valid and invalid JSON, TypeScript, Python, and commented
`tsconfig.json` so unavailable engines cannot hide a broken gate.
