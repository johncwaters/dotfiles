---
name: reviewing-prs
description: "Reviews a GitHub pull request and posts one batched review of inline comments, a no-findings note included, from one reviewing-code pass over its base and head SHAs. Fixes and pushes nothing. Use when asked to review a PR, review somebody's changes, or leave review comments on GitHub."
hooks:
  Stop:
    - hooks:
        - type: command
          command: "node $HOME/.claude/hooks/engine-gate.mjs"
---

# PR Review

Reviews somebody's pull request and leaves a record; the work stays intact. No file edits, no fixes, no checkout, and no `git` write beyond the fetch in Step 1: the working tree may hold work that is not yours. Uncommitted local work goes to `/gating-reviews` instead.

`${CLAUDE_SKILL_DIR}/scripts/pull-request.mjs` does the fetching, anchor checks, and JSON, so none of that needs a second look by hand.

## Step 1: Resolve the pull request

```
node ${CLAUDE_SKILL_DIR}/scripts/pull-request.mjs resolve [<number or URL>] --repo <clone>
```

With no number it takes the current branch's PR. It fetches the head and base, and prints the PR, `baseSha` (the merge base, so commits landed on the base since the fork stay out), `headSha`, the changed files, and `pullFile`.

No PR found: say so and stop, leaving local changes unreviewed.

## Step 2: Review

Invoke `/reviewing-code` with `baseSha`, `headSha`, the repo path, the changed files, and the PR's title, body, author, and target branch verbatim, the only record of the intent behind the change.

`VERDICT: FAILED`: run it once more, since the usual cause is a dead lane process. Failing twice, report the failure and post nothing: a partial review posted as complete misstates how much was looked at.

## Step 3: Draft

Post every completed review without asking, zero findings and draft PRs included: the carbon unit chose a posted record over being asked.

The review and its comments post as the agent under the Glimmervoid footer, so write each one with `writing-as-agent` on its GitHub path before posting. Load that skill first, then run:

```
node ${CLAUDE_SKILL_DIR}/scripts/pull-request.mjs draft <pullFile> <REVIEW_FILE> --degraded <lanes, or none>
```

It builds the whole review from the `REVIEW_FILE`: event, tags, sides, footers, and the lint. It approves a passing verdict only when no lane was degraded or truncated and the PR is not the carbon unit's own. Each finding's wording lands in its own `finding-<n>.md`. Read each one against `writing-as-agent` and rewrite it in that file, then rerun with `--reworded`, when:

- it breaks a `writing-as-agent` rule for GitHub
- the lint flags it
- it is `AMBIGUOUS` and does not already read as an open question with both readings stated
- it reads as an order to this session rather than advice to the author

## Step 4: Post

Run the printed `gh api` command as its own call: `guard-workflow` reads the body file for the footer before the command runs. One batch sends one notification, so add no summary comment.

If the batch is refused, run the same script with `split <pullFile>`, then each command it prints, and say in the report that the fallback was used.

## Step 5: Report

```
## PR #<n> <title>
Verdict: <VERDICT>   Actionable: <n>   Range: <baseSha>..<headSha>   Files: N   Lines: N
Lanes: <tag>, <tag>   Degraded: <tag> (<reason>)
Findings: <n> CRITICAL, <n> HIGH, <n> MEDIUM, <n> LOW, <n> NIT
Posted: <yes, as APPROVE or COMMENT, N inline + M in review body, link | no, review failed>

### Findings
- path:line [SEVERITY] [<tag>] problem. fix.
(most severe first)
```

## Scripts

- `scripts/pull-request.mjs`: `resolve` in Step 1, `draft` in Step 3, `split` when Step 4's batch is refused.
