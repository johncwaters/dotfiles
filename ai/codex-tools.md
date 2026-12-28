<codex_tools>
Skills name Claude Code tools. In Codex, use these instead:
- A /<skill> a rule, skill, or hook names, such as /gating-reviews then /landing after a denied `git commit`: read `~/.agents/skills/<name>/SKILL.md` and run it yourself now, never report it as a step for the carbon unit. A session the carbon unit started is the main loop under `<scope>`; only a `codex exec` another agent dispatched is the externally dispatched CLI.
- A build, test suite, or install `<execution>` sends to the background: Codex yields a long command on its own, so keep working and read its output when it returns.
- Agent or Task with a `subagent_type` of `general-purpose`: call `spawn_agent` and `wait_agent` for its result; for qa-swarm or plan-challenge lanes, use `Workflow` below.
- AskUserQuestion: call `request_user_input_async` (or `request_user_input` when exposed; if neither is available, ask the carbon unit in your reply and wait).
- Workflow({name, args}), such as qa-swarm or plan-challenge: write `args` as JSON to a temp file, run `node ~/.claude/workflows/agy/codex-workflow.mjs <name> <args file>` in the background with escalated permissions, outside your sandbox, since each lane is its own `codex exec` that needs `~/.codex` and the network, and read its stdout as the Workflow result; it runs each lane as a `codex exec` with the Claude lane body as its instructions and converges them by the workflow's own code, so never run the lanes or converge their findings by hand.
</codex_tools>
