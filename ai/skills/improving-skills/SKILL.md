---
name: improving-skills
description: "Improves the shared skills and the agent coding rules in an unattended loop: measures each edit on frozen cases, keeps only what costs less at about equal quality, has agy Neon audit it, lands it, and can roll it back. Use for /improving-skills, \"run the skill loop\", or undoing a loop change."
---

# Improve skills

Make every shared skill and the agent coding rules cheaper to use without making them worse, one proven change at a time.

## Input

```
/improving-skills                     supervise the loop from this session
/improving-skills attempt <skill>     work one skill until it rests (what a worker runs)
/improving-skills cases <skill>       write and freeze one skill's cases
/improving-skills rollback <target>   undo a landed change: a commit, a skill, or all
```

`coding-rules` goes wherever a skill's name does. It stands for the `code_` sections of `ai/AGENTS.md` and the lint rules in `agent-lint/tools`; the hook code that applies them is off limits, as is every other rule.

`<skill-dir>` is the directory this file was loaded from. State, cases, and results stay in `~/.local/state/dotfiles/skill-loop/`, out of every repo: the cases hold private transcript text and the repo is public.

## Output

Skill changes on main, one commit each, every one measured and passed by agy Neon; a ledger of every attempt; and `loop.ts status` as the report.

Off limits to the loop: this skill, which holds its own measuring and auditing code, and the work profile's skills. Judge a skill by its cases alone. How often it is used says nothing, because most use happens on another machine.

## Step 1: Pick the role

- `attempt`: follow [subskills/attempt.md](subskills/attempt.md), then stop.
- `cases`: follow [subskills/cases.md](subskills/cases.md), then stop.
- `rollback`: run `audit.ts rollback <target>`, report what it printed, then stop. A conflict pushes nothing and names the files later edits overlap; settle those with the carbon unit.
- No argument: this session supervises. Run it at `xhigh` effort and continue below.

## Step 2: Supervise one turn

1. `audit.ts verify`. Roll back each `UNAUDITED` commit it lists, then raise attention naming it: an agent landed around the audit.
2. Read the Glimmervoid accounts. Fill Personal Max first, then every other Claude account with room, up to the session limit and to what free memory allows: a worker and its eval runs need about 2 GB, and under 3 GB available means no new worker this turn.
3. For each free slot, `loop.ts next --in-work <skill>,<skill>` with the skills live workers hold (leave the flag out when there are none), then spawn a worker on that account in this repo, at `medium` effort, named `skill loop: <skill>`, with the prompt `/improving-skills attempt ai/skills/<skill>`: the folder, since `ai/hooks/skill-run.mjs` takes a bare skill name in a spawn prompt for an order to run that skill. For `coding-rules` the prompt ends in the bare name, since it has no folder.
4. A worker that finished: read its last message, close it, and refill its slot. One that stopped at a usage limit keeps its state and resumes after the reset; one idle without a verdict gets one message asking for its state, then is closed, and its skill is picked again.
5. Set a wake for the earliest of: 45 minutes from now, or the next account reset when every account is limited. `IDLE` with no live worker: wake once a day, since a changed file, model, or recorded failure readies a skill again.

Show `loop.ts status` in the Display pane when a change lands or a skill comes to rest.

## Scripts

- `loop.ts`: state of the loop; `status`, `next`, `start`, `apply`, `adopt`, `record`, `transcripts`, and `release` for a skill held after a rollback.
- `measure.ts`: runs the frozen cases; `baseline` and `freeze` for a case writer, `compare` for the current version against a candidate.
- `audit.ts`: the gate on landing; `change` asks agy Neon, `promote` refuses what it did not pass, `verify` checks main, and `rollback` undoes.

## Check

`audit.ts verify` prints `VERIFIED`, every live worker holds a different skill, and a wake is set.
