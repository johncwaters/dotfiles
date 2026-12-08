# Review

One review is the gate. What you fix after it is checked by re-running each
finding's proof and then the suite.

**Skip the review** for a pure rename or a reviewer's suggestion applied verbatim, with
passing tests, when the stamped paths change nothing else; code the carbon unit dictates is a logic change and gets the review. Go straight to **Stamp the tree**.

**Step 0, once.** Run `cleaning-ai-slop` on preflight's `paths` as its file list. Edit existing files only, including tests; run existing tests only. Limit naming, error-handling cleanup, and low-value test removal to lines already changed.

**Then one review, the fixes, and the commit.** Each finding carries a `Proof:`; re-run
that proof in place of a confirming review.

1. Invoke `/reviewing-code` with target `working`, the repo path, preflight's `paths`
   as `--paths`, and one or two sentences of what changed and the goal
   it serves. Use only `working`: `land.ts` stages the whole stamped
   scope, untracked files included, so a `staged` review would approve a subset of it.
2. Act on `VERDICT`, `TRUNCATED`, and the rows, not the HIGH+ `ACTIONABLE` count:
   - `VERDICT: FAILED`: the review did not complete. Re-run it once. Failing twice, stop
     and report; a failed review counts only as failed.
   - An `AMBIGUOUS` finding at MEDIUM or higher: when a decision in the design spec or
     intent settles it, apply that decision: fix it makes it `ACTIONABLE`, with the
     decision written into its body, and it joins the batch below; leave it makes it a
     `NIT`. When none settles it, surface it as a design question with both readings
     stated, as a spec surfaces an open decision, and act on the answer the same way. Report LOW
     `AMBIGUOUS` findings without interrupting.
   - `ACTIONABLE` at MEDIUM or higher: fix exactly those by [Fix](fix.md). LOW findings
     and `NIT`s are listed in the commit report and left alone.
   - No `ACTIONABLE` finding at MEDIUM or higher: go to **Stamp the tree**.
3. Report each fixed finding's outcome, then run the covering suite if any was fixed:
   - `FIXED`: one line in the commit report.
   - `UNVERIFIED`: the finding goes in the stamp's `unverifiedFindings`.
   - `DECLINED`: a proof that shows no defect refutes the finding; one that still shows
     it leaves a live defect. Either goes in the commit report.
   - A failing suite is yours to fix at the root cause. Re-run every `FIXED` finding's
     proof after that edit; the review is not run again for it.
   - A failing test is pre-existing only when an `origin/<mainline>` worktree on the
     checkout's dependencies fails it with the same error: `git worktree add --detach
     <scratchpad>/base origin/<mainline>`, symlink the checkout's `node_modules` into it,
     run the test there, then `rm` the symlink and `git worktree remove` the worktree
     without `--force`. Proceed without blocking or asking the carbon unit: name it in
     the stamp's `preexistingFailures`.

**Stamp the tree** last, after every fix, skipped review included:
`node "$HOME/.claude/skills/landing/stamp.ts" write --gate gating-reviews --paths <preflight paths> --findings <file> [--review-file <REVIEW_FILE>]`
with `{liveFindings, unverifiedFindings, preexistingFailures, truncatedLanes, droppedUnproven}`
in a file saved with Write, each entry of the two findings lists `{severity, file, summary}`;
`preexistingFailures` and `truncatedLanes` are plain strings. A live or `UNVERIFIED` MEDIUM+ on any branch
stamp makes `land.ts --promote` return `PROMOTE_WITHHELD`. Exit 30 to 32 prints its fix; UI evidence is a zero-shift `layout-shift.mjs --report` from `/designing-ui`.

A `TRUNCATED` line naming a lane goes in the commit report, since nothing sweeps for the
overflow that lane dropped, and so does a nonzero `Dropped unproven` count from the review
summary, since those rows bypassed triage.

**A merge you resolve by hand invalidates the review of the branch it lands on.** A clean
merge is not a safe merge: integration can change a helper in one file while the reviewed
change adds its caller in another. Where [recovery](../../landing/subskills/recovery.md) says **re-review**, it means
steps 1 to 3 of this review, then the covering suite, run fresh on the merged tree.

One carve-out, and only one: merging `origin/<branch>` into the same local branch needs no
re-review, because whatever is on the remote was reviewed by whoever landed it. Every other
merge, a feature branch into an integration branch included, is a combination nothing has
looked at.

