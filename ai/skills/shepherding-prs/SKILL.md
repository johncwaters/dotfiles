---
name: shepherding-prs
description: Shepherds the carbon unit's open pull requests to merged once opened. Fixes red checks at the root cause, merges the base into conflicts, answers every human and bot review thread, review body, and conversation comment, approved or not, requests approval, and merges through each repo's own path, handing back only decisions that are the carbon unit's. Use for /shepherding-prs, "get it merged", "watch pr", "shepherd these", or "usher my PRs to merged".
---

# Shepherd PRs

## Input

Pull requests as URLs, `owner/repo#n`, or bare numbers in the current repo; a stack URL; or `all`, read from `glimmervoid prs`. More can arrive mid-chat.

## Output

Each PR merged and confirmed, or handed back with the one decision the carbon unit owns. One glanceable checklist of every held PR in the invoking chat after every pass.

## Step 1: Take the PRs and the approval

Running this skill on named PRs is the carbon unit's explicit approval to merge exactly those PRs, which satisfies repo rules asking for approval in the conversation (PostHog/posthog `AGENTS.md`). Open the first checklist with the line `Merge approved by the carbon unit for: <refs>`, and add to it each PR handed over later. Merge only PRs this run was given. A stack is one unit: list its layers with `gh api repos/<repo>/stacks` and hold them together.

## Step 2: Hand each PR to a child

The invoking chat is the coordinator. Decide who works each PR or stack once, when it enters the run, and keep that choice until it merges. With Glimmervoid present and two or more PRs or stacks held at that moment, spawn a child for it through its `session` tool (`spawn`, done line `<ref> merged`) with this prompt:

`Run /shepherding-prs as the child for <ref>. Merge approved by the carbon unit for <ref> in the coordinator chat. Start with glimmervoid checkout <owner/repo>, gh pr checkout <n>, glimmervoid link-pr <url>. Send the coordinator one status line per pass, and end with "merged <sha>" or "handBack: <decision>".`

A child skips Steps 1, 2, and 4: it runs Step 3 and Step 5 for its own PR and reports with `send`. The coordinator runs Step 3 itself, one after another, for every PR given no child: one PR or one stack held alone, or any PR without Glimmervoid.

## Step 3: Run a pass

Run `node ~/.claude/skills/shepherding-prs/pr-state.ts <refs>`. For each PR, act on its `next` as `references/pass.md` says, from the PR's own checkout.

## Step 4: Show the checklist

Read the children's messages (`session read`) and run `pr-state.ts` over every held PR. One row per PR: `<repo>#<n>`, then checks, conflicts, threads, approval, queue, and next, each as a short status (`ok`, `2 failing`, `3 open`, `waiting`, `merged <sha>`). Hand-backs go under the table, one line each, naming the decision needed; relay the carbon unit's answer to that child with `session send`. Close a child with `session close` once its PR is merged.

## Step 5: Wait for the next pass

Every held PR merged or handed back: post the final checklist and end the run. Otherwise schedule the next pass and end the turn:

- Glimmervoid present: its `wake` tool, `in` 2m after a push, 10m while checks, a queue, or children run, 30m while waiting on a person, with the text `/shepherding-prs <refs still open>` (a child adds `as the child`).
- Otherwise: `ScheduleWakeup` with the same prompt and delays.

Waiting happens only through these wakes, so it survives the session going idle and costs no turns.

## Scripts

- `pr-state.ts`: prints one JSON entry per PR with its checks, threads, unanswered comments and review bodies (no thumbs-up from the carbon unit since their last edit), human approvals of the head, merge path (`repoSkill`, `githubQueue`, `directSquash`), and the typed `next` action; exits 2 when a PR cannot be read.

## Check

- Every PR in the run is merged with its merge commit shown, or listed as handed back with its decision.
- No unresolved thread and no unanswered comment or review body remains on a merged PR, approved or not.
- A wake is scheduled whenever a PR is still open.
- Every child session is closed once its PR merged.
