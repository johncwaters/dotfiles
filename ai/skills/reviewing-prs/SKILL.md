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

No file edits, no fixes, no checkout, and no `git` write beyond the fetch in Step 1: the working tree may hold work that is not yours. Uncommitted local work goes to `/gating-reviews` instead.

## Step 1: Resolve the pull request

```
node ${CLAUDE_SKILL_DIR}/scripts/pull-request.mjs resolve [<number or URL>] --repo <clone>
```

Given a number or URL and no finished review, send these in the same message:

- `/reviewing-code`, naming the PR and clone
- with no Workflow tool and no mapping for one, a read of `~/.claude/workflows/qa-swarm.js`, which its Step 2 then needs

With no number, `resolve` runs alone on the current branch's PR, since there may be none.

No PR found: say so and stop, leaving local changes unreviewed. On any other failure, start no review until `resolve` succeeds.

## Step 2: Review

Follow `/reviewing-code`, invoked now if Step 1 did not, on `baseSha` (the merge base, so later commits on the base stay out), `headSha`, the repo path, and the changed files. The `ruleLanes:` JSON is its Step 2 router's output for this range, so go straight to the lanes; run the router only when that line says `none` or all lanes are asked for. Its context is the PR's title, body, author, and target branch verbatim, the only record of the change's intent.

`VERDICT: FAILED`: run it once more. Failing twice, report the failure and post nothing: a partial review posted as complete misstates how much was looked at.

## Step 3: Draft

Post every completed review without asking, zero findings and draft PRs included.

The review and its comments post as the agent, so load `writing-as-agent` first and hold each finding's `body` in the `REVIEW_FILE` to its GitHub path. Reword one that:

- breaks a rule there
- is `AMBIGUOUS` and not yet an open question with both readings stated
- reads as an order to this session rather than advice to the author

Write only the new wording to `finding-<n>.md` beside `pullFile`, `n` being its place in the `REVIEW_FILE` from 1, and add `--reworded`. Then, with any check that the clone is intact in the same call:

```
node ${CLAUDE_SKILL_DIR}/scripts/pull-request.mjs draft <pullFile> <REVIEW_FILE> --degraded <lanes, or none> [--reworded]
```

It keeps every other body word for word, adds the tags and footers, and approves a passing verdict only when no lane was degraded or truncated and the PR is not the carbon unit's own. Open nothing it writes, unless the lint flags a finding: reword that file and rerun with `--reworded`.

## Step 4: Post

Run the printed `gh api` command as its own call: `guard-workflow` reads the body file for the footer first. One batch sends one notification, so add no summary comment.

If the batch is refused, run the same script with `split <pullFile>`, then each command it prints as its own call, and report the fallback.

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

- `scripts/pull-request.mjs`: fetches, routes lanes, checks anchors, lints, and builds the JSON.
