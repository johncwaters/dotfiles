---
name: landing
description: "Lands reviewed work: reads the review stamp, runs land.ts to commit exactly the stamped tree and push (or commit locally), then promotes to mainline or leaves the branch for /opening-prs per machine policy. Load before git. Use for /landing, \"commit this\", \"commit and push\", \"commit locally\"."
---

# Commit

You own the disclosure check, the message, and recovery. Stage, commit, push, or merge by hand
only where this file or [recovery](subskills/recovery.md) says to. A normal landing is two Bash
calls: one read, one land.

## Step 1: read everything at once

Run this as one call from inside the repo:

```
STAMP="$HOME/.claude/skills/landing/stamp.ts"
node "$STAMP" verify
git diff HEAD "$(node "$STAMP" pin)"
PUSH_REMOTE=$(git for-each-ref --format='%(push:remotename)' "$(git symbolic-ref -q HEAD)")
git log -p --cc HEAD --not --remotes="${PUSH_REMOTE:-origin}"
git status -sb
```

The diff includes new files; the log is every commit not yet on the remote the branch pushes
to. Read the rest of any part that was cut or failed, and another file only for a question this
output raises. When that remote is not `origin` and you will pass `--promote`, repeat the log
with `--remotes=origin`.

- `matches: false` with working changes: no gate judged this tree. Run the gate the stamp
  names, or `/gating-reviews`.
- A clean tree with unpushed commits: after the disclosure check, run `land.ts` with no message.
- No `policy` field: run `land.ts` without `--promote` and report the warning; bootstrap is the
  carbon unit's to run.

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
  `--no-push` and without `--promote`. Use the private channel `SECURITY.md` names, if any.
  On GitHub, open a draft advisory with `gh api repos/<owner>/<repo>/security-advisories`,
  create its private fork through the advisory's `forks` endpoint, push the commit there, and
  report the advisory URL. With neither, report the local commit.

Everything else lands normally. On a public remote the message is public text: name the defect
class; keep exploit steps and customer identities out.

## Step 3: land

Write the message and land in one call:

```
LANDING="$HOME/.claude/skills/landing"; MESSAGE=$(mktemp); echo "$MESSAGE"
cat > "$MESSAGE" <<'END_MESSAGE'
<message>
END_MESSAGE
node "$LANDING/preflight.ts" --check-message "$MESSAGE" &&
  node "$LANDING/land.ts" [--promote] [--no-push] --message-file "$MESSAGE"
```

The check runs first because `land.ts` finds an incident id in the message only after the
commit exists. If a hook blocks the call over the message text, put the message in a scratch
file with Write, then run both scripts on that file. A rerun that still has to commit reuses
the printed path.

The message is a conventional commit: a description of at most 72 characters with no final
period, a body saying why, then one last block of one-line trailers:

- `Not-tested:` for each of the stamp's `unverifiedFindings`; `Constraint:` for each of its
  `preexistingFailures`. Each live MEDIUM+ finding goes in the body.
- `Ticket: <spec-slug>/<ticket-id>` only on the commit that lands one ticket of an intent.
- Leave out `Co-Authored-By`, and `Scope-risk`, which `land.ts` adds.

Flags:

- `--promote`: when `policy.afterCommit` is `promote`, unless the disclosure check held the
  change back or the carbon unit asked for commit-only (`commit only`, `don't merge`).
- `--no-push`: only for local-only work the carbon unit asked for, or a held-back change.

## Scripts

- `stamp.ts`: reads the stamp in step 1.
- `land.ts`: commits and pushes in step 3.
- `preflight.ts`: checks the message in step 3.
- `resolve-changelog.ts`: starts conflict resolution.

## Outcomes

The JSON is the evidence: a branch in `promoted`, or `branchPushed: true`, is a push the remote
accepted, also under `NOTHING_TO_COMMIT`, unless a warning says it stayed local. Report from
it without checking git or GitHub again: one line with the outcome, short hash, and subject,
then one per fix and per warning.

A feature push rejected because the remote branch moved needs one call and no force push:

```
git fetch origin && git --no-pager log -p HEAD..origin/<branch> &&
  git merge --no-edit origin/<branch> &&
  node "$HOME/.claude/skills/landing/land.ts" <same flags, no message>
```

Otherwise act on `next`:

- `proceed`: go on to the next step.
- `runGate`: run `gate`, then land again. With `commits` (oldest first), pass them to the
  gate, which reruns `land.ts --promote` itself.
- `rerun`: rerun `script` with the same flags once `after` is done. Any other push or promote
  failure, or a merge conflict, follows
  [Push and promote recovery](subskills/recovery.md#push-and-promote-recovery).
- `fixAndRerun`: fix each of `items`, then rerun. For a flagged file, path, or secret, read
  [recovery](subskills/recovery.md#a-flagged-file-that-belongs) first.
- `resolveConflicts`: follow [Conflict resolution](subskills/recovery.md#conflict-resolution).
- `relay`: pass `report` on verbatim, then continue the caller's flow. `stop`: relay `report`.

## After the commit

By `policy.afterCommit`:

- `promote`: `land.ts` already did it. Asked to "just merge it quickly", rerun `land.ts`.
- `pull-request`: keep the branch unmerged everywhere; merging belongs to the PR host. Run
  `/opening-prs` without asking, unless the disclosure check held the change back (a pull
  request discloses it too), commit-only was asked for, `/opening-prs` cannot serve the remote,
  or a pull request is already open, which the push updated: then report and stop. `/reviewing-prs` runs only when asked for by name.
- `unresolved`: GitHub could not say who owns the repo. Report the warning and the pushed
  branch, skip a second lookup, and ask the carbon unit whether to promote (rerun
  `land.ts --promote` with no message) or open a pull request.
