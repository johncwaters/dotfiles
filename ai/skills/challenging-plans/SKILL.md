---
name: challenging-plans
description: "Challenges a plan with read-only lanes: simplify argues to cut, shrink, or merge each step, and scale, for growing data, argues for the lowest bound. The caller rechecks each verdict and stamps a CHALLENGE line. Use when specifying reaches its challenge step or a drafted plan needs a challenge."
---

# Plan Challenge

Every step is guilty until justified. The only legal moves are cut, shrink, merge, keep; drop a challenge that proposes a new step.

**Input.** The draft plan with numbered steps, the goal in one or two sentences, and the repo path. When the caller knows what the goal tolerates (stale reads, a lost write, one writer, tail latency), the goal names it: an unstated tolerance cannot cut the step that guards against it.

**Output.** The revised plan, the ledger, and as the last line the stamp. Writing a ledger or stamp without running the lanes is a violation. Step 3 is the whole contract `specifying` validates: look it up nowhere else.

## Step 1: Run the lanes

Handed the workflow's return for this plan and repo: go to Step 2; the workflow script adds nothing.

`simplify` always runs; add `scale` to `lanes` when any step loops over data that grows with use (rows, files, board elements, requests, sessions). Restate a prose plan as a numbered list (`1.`, one line per step at column zero), then call `Workflow({name: 'plan-challenge', args: { goal, planText, repoPath, lanes }})`, always by `name`: the `Workflow(plan-challenge)` allow rule matches named runs only. To re-run a dead lane retry under `resumeFromRunId`, add a new `retryAttemptId`.

Workflow tool absent and no mapping for one in your tool notes: read `~/.claude/workflows/plan-challenge.js`, spawn its selected lanes in one message, and parse them by its rules.

No lane surviving is no challenge: return the plan unstamped.

## Step 2: Judge

Read the return and the evidence it cites in one turn. Per step, take the most aggressive verdict (CUT beats SHRINK beats KEEP); it applies only when its evidence holds in the repo, and `unverified` or contradicted evidence is rebutted. A verified CUT or SHRINK is escaped only by naming the concrete failure without the step; "might need it later", "best practice", and "small anyway" lose. A scale SHRINK is escaped only by naming the fact that bounds the input (an enum, a config cap, a fixed list) and where it lives.

## Step 3: Record, revise, and stamp

The ledger is JSON: `lanes`, the names of the surviving lanes, and `steps`, one entry per original step with its number as `step` and:

- `unitIds`: the spec units the step judged; empty for a plan with no spec.
- `verdicts`: one per surviving lane, as returned (`step`, `verdict`, `because`, `evidence`), with `lane` added. Copy them by script when the return is a file.
- `outcome`: `kept`, `shrunk`, or `cut`; a merged step is `shrunk`; `shrunk` and `cut` need a lane CUT or SHRINK.
- `rebuttal`: only on a kept step that drew a CUT or SHRINK, and required there.

Apply the outcomes, merge and renumber, one short line per step. Under the steps, list a `Bounds:` block, one line per surviving step: a scale SHRINK's lowered bound, `O(n) in rows; no cache` for a same-bound cache SHRINK, every absorbed bound for a merge, or `O(n²) in rows; O(n log n) needs an index on created_at` when a scale KEEP named the infrastructure a lowering needs. End with the stamp, counted from the outcomes, adding `(lanes: <surviving>)` only when a requested lane died:

```
CHALLENGE: <kept> kept, <shrunk> shrunk, <cut> cut
```
