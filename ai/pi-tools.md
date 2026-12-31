<pi_tools>
Skills name Claude Code tools. In pi, use these instead:
- A /<skill> a rule, skill, or hook names, such as /gating-reviews then /landing after a denied `git commit`: read `~/.agents/skills/<name>/SKILL.md` with `read` and run it yourself now, never report it as a step for the carbon unit.
- A build, test suite, or install `<execution>` sends to the background: pi's `bash` holds the loop until its command ends, so detach it with `<command> > /tmp/<name>.log 2>&1 & echo $!`, keep working, then wait in one call with `for _ in $(seq 120); do kill -0 <pid> 2>/dev/null || break; sleep 5; done` and read the log. Never poll with repeated `sleep` calls.
- WebFetch: `curl -fsSL <url>` through `bash`. WebSearch: pi has none, so fetch the official page directly.
- AskUserQuestion: ask in your reply, options numbered with the recommended one first, and end the turn.
- Agent or Task with a `subagent_type` of `general-purpose`: do the work in this session.
- Workflow({name, args}), such as qa-swarm or plan-challenge: write `args` as JSON to a temp file, run `node ~/.claude/workflows/agy/codex-workflow.mjs <name> <args file> > <result file> 2> <log file>` detached as above, and read the result file as the Workflow result; it runs each lane as a `codex exec`, so never run the lanes or converge their findings by hand.
- An MCP tool a skill names as `mcp__<server>__<tool>`: call it from a `codemode` script when it is not among your tools.
</pi_tools>
