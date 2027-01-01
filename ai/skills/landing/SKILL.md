---
name: landing
description: "Lands reviewed work: runs land.ts to commit exactly the stamped tree and push (or commit locally), then promotes onto mainline or leaves the branch for /opening-prs per machine policy. Use for /landing, \"commit this\", \"commit and push\", \"commit locally\". To land, load before any git command."
---

# Commit

A review gate stamps the tree; `land.ts` commits exactly the stamped paths, pushes, and
promotes. You own the disclosure check, the message, and recovery. Stage, commit, push, or
merge by hand only within [recovery](subskills/recovery.md). A normal landing is one read
and one land.

## Step 1: read everything at once

Run this as one call from inside the repo:

```
node "$HOME/.claude/skills/landing/stamp.ts" verify
git diff HEAD "$(node "$HOME/.claude/skills/landing/stamp.ts" pin)"
PUSH_REMOTE=$(git for-each-ref --format='%(push:remotename)' "$(git symbolic-ref -q HEAD)")
git log -p --cc HEAD --not --remotes="${PUSH_REMOTE:-origin}"
git status -sb
```

It prints the stamp, `policy`, and `remoteVisibility`, then the working changes, new files
included, then every commit not yet on the remote the branch pushes to. Read the rest of any
part that was cut or failed, and another file only for a question this output raises. When that
remote is not `origin` and you will pass `--promote`, repeat the log with `--remotes=origin`.

- `matches: false` with working changes: no gate judged this tree. Run the gate the stamp
  names, or `/gating-reviews`.
- A clean tree with unpushed commits needs no stamp or message: after the disclosure check,
  run `land.ts` with no message.
- No `policy` field: the machine profile is unapplied or invalid. Run `land.ts` without
  `--promote` and report the warning; bootstrap is the carbon unit's to run.

## Step 2: disclosure check

A push publishes the diff and message, to everyone on a public repo. Decide whether all of the
Step 1 output, unpushed commits included, should reach the remote; an earlier held-back commit
among them holds back this landing too. Treat `remoteVisibility.visibility` of `public` or
`unknown` as public; `private` and `internal` are not. It describes `origin`, so treat any other
push remote as public too. Keep these off a public remote:

- **Credentials, customer names or data, PII, internal hostnames, incident details.** Strip
  them from the tree and the message. When an unpushed commit carries one, first fold the
  unpushed range into the working tree with `git reset --soft "$(git merge-base HEAD <base>)"`,
  where `<base>` is `@{upstream}`, or `origin/<mainline>` without one, so no pushed commit
  keeps it. Rerun the gate, then land. A secret that already reached a remote needs rotating,
  not just deleting; name it in the report.
- **A fix for an exploitable vulnerability not yet disclosed, its regression test, or a message
  describing the attack.** The diff alone shows attackers what was open. Run `land.ts` with
  `--no-push` and without `--promote`. Use the private channel `SECURITY.md` names, if
  any. On GitHub, open a draft advisory with `gh api repos/<owner>/<repo>/security-advisories`,
  create its private fork through the advisory's `forks` endpoint, push the commit there, and
  report the advisory URL. With neither, report the local commit.

Everything else lands normally. On a public remote the message is public text: name the defect
class; keep exploit steps and customer identities out.

## Step 3: land

In one reply, save the message with the Write tool in the session scratchpad (in a Bash
command, a secret path in its text trips Safety Net), then run:

```
node "$HOME/.claude/skills/landing/preflight.ts" --check-message <file> &&
  node "$HOME/.claude/skills/landing/land.ts" [--promote] [--no-push] --message-file <file>
```

The check runs first because `land.ts` finds an incident id in the message only after the
commit exists. The message is a conventional commit: a description of at most 72 characters
with no final period, a body saying why, then one last block of one-line trailers:

- `Not-tested:` for each of the stamp's `unverifiedFindings`; `Constraint:` for each of its
  `preexistingFailures`. Each live MEDIUM+ finding goes in the body.
- `Ticket: <spec-slug>/<ticket-id>`, one line for each ticket of an intent this commit lands, so
  a squash repeats the lines of the commits it replaces; a resumed build reads them to find the
  tickets left.
- Leave out `Co-Authored-By`, and `Scope-risk`, which `land.ts` adds.

Flags:

- `--promote`: when `policy.afterCommit` is `promote`, unless the disclosure check held the
  change back or the carbon unit asked for commit-only (`commit only`, `don't merge`).
- `--no-push`: only for local-only work the carbon unit asked for, or a held-back change.

## Scripts

- `stamp.ts`: step 1, reads the stamp.
- `land.ts`: step 3, after the disclosure check.
- `preflight.ts`: step 3, gates, and recovery.
- `resolve-changelog.ts`: first in a rebase or merge conflict.

## Outcomes

The JSON is the evidence: a branch in `promoted`, or `branchPushed: true`, is a push the remote
accepted, also under `NOTHING_TO_COMMIT`, unless a warning says it stayed local. Report from
it without checking git or GitHub again: one line with the outcome, short hash, and subject,
then one per fix and per warning.
Otherwise act on `next`:

- `proceed`: go on to the next step.
- `runGate`: run `gate`, then land again. With `commits` (oldest first), pass them to the
  gate, which reruns `land.ts --promote` itself.
- `rerun`: rerun `script` with the same flags once `after` is done. A feature push rejected
  because the remote branch moved needs only `git fetch origin`, a merge of
  `origin/<branch>`, and the rerun, with no force push. Any other push or promote failure, or
  a merge conflict, follows
  [Push and promote recovery](subskills/recovery.md#push-and-promote-recovery).
- `fixAndRerun`: fix each of `items`, then rerun. For a flagged file, path, or secret, read
  [recovery](subskills/recovery.md#a-flagged-file-that-belongs) first.
- `resolveConflicts`: follow [Conflict resolution](subskills/recovery.md#conflict-resolution).
- `relay`: pass `report` on verbatim, then continue the caller's flow. `stop`: relay `report`.

## After the commit

By `policy.afterCommit`:

- `promote`: `land.ts` already did it. Asked to "just merge it quickly", rerun `land.ts`.
- `pull-request`: keep the branch unmerged everywhere; merging belongs to the PR host. Report
  and stop when the disclosure check held the change back, since a pull request discloses it
  too, when commit-only was asked for, when `/opening-prs` cannot serve the remote, or when a
  pull request is already open, since the push updated it. Otherwise open one with
  `/opening-prs`, without asking. `/reviewing-prs` runs only when asked for by name.
- `unresolved`: GitHub could not say who owns the repo. Report the warning and the pushed
  branch without retrying the lookup, then ask the carbon unit whether to promote (rerun
  `land.ts --promote` with no message) or open a pull request.
