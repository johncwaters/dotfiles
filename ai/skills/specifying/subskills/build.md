# Build

One parent integrates tickets in order and owns every gate. Use the generated `build.strategy` so each worker starts with its prerequisites in place.

- For `swarm`, dispatch each wave before its first remaining ticket. Follow `delegating-work` and MODELS.md. Keep singletons local. For larger waves, use one isolated worktree per remaining ticket at the parent HEAD.
- Follow `build.strategy.handoff.launch`. For `await-spawn-reply`, start one worker, record its returned ID, then start the next while the first works. At capacity, wait for a free slot. On an uncertain launch, reconcile live children before resending that ticket.
- Include `build.strategy.handoff.workerBrief` verbatim with each ticket, raw request, inventory IDs, scopes, checks and the first accepted example when available. For older waves missing `handoff`, use the same launch order and the verification guidance in `delegating-work`. Workers return a patch and check results without landing or delegating.
- Wait for the wave. Apply each patch in ticket order at step 3. Reject changes outside its scope. On conflicts, changed prerequisites or missing isolation, finish affected tickets locally. Finish the wave through step 5 before starting another. Log the actual route and any fallback in the closeout so the trial measures use.
- For `serial`, expired trials or older intents without a strategy, work locally.

1. Read `<slug>.intent.json`. Its objective, criteria and boundary bind every ticket; its `reviewGate` names the gate every ticket passes, `gating-reviews` when absent.
2. For a versioned plan, run `node <skill-dir>/coverage.ts <spec.json>` and resume at the first pending ticket. For older intents, list tickets with `git log --since=<when the intent file was written> --format='%(trailers:key=Ticket,valueonly)'`; each prints as `<slug>/<id>`, and an older one belongs to an earlier design spec of the same name. Resume at the first ticket still missing.
3. Work one ticket: study its `Read first` paths, change only its `writeScopes`, and finish when every criterion holds, each command it names exits 0, and the repo's own typecheck, lint and tests pass. A path the ticket's own change forces, a fix its review gate proved there included, joins its `writeScopes` without asking when the edit settles nothing the design spec left open: add it to the unit's `changes`, with the `budgetWaiver` of `slice.md` step 3 if the reading budget then fails, and name it in the ticket's commit body. A path joined during the gate joins its fix step's write scope, and preflight reruns with it in `--paths` before the stamp, so the commit carries it. Ask only when the path brings a new decision.
4. Before the last ticket's gate, confirm each criterion of the intent against the landed commits and the working tree. Invoke the `<reviewGate>` skill over the ticket's work with one commit carrying the trailer `Ticket: <slug>/<id>`, commit-only (no `--promote`, no PR) for every ticket but the last; the last lands by [`policy.afterCommit`](#landing-by-policyaftercommit). `gating-reviews` lands the ticket through the `landing` skill under that instruction.
5. A `NOT_REVIEWED` result from landing returns to step 4. Then start the next ticket.
6. `PROMOTE_WITHHELD` on the last ticket is acted on by its `next`: fix and rerun for a blocking finding, the `gating-reviews` skill with its `commits` for commits not landed through `land.ts`. A resumed build whose tickets have all landed finishes the last ticket's landing by [`policy.afterCommit`](#landing-by-policyaftercommit).
7. For a generated build plan, run `node <skill-dir>/coverage.ts <spec.json> --verify` in the parent after the last ticket lands, before archiving. Only run trusted checks. Show the item count, tree, dependencies and failed or missing proof in Display. Resolve failures and rerun. Report waived checks as unverified. Use worker reports for diagnosis only.
   - The checks run in a fresh copy of the tracked files, without ignored files or `.git`, so a repo whose checks need generated ones commits an executable `script/setup`, which runs first. A command is stopped after 600 s.
   - A ticket landed in a commit without its trailer, such as a squash, stays `pending` until `--landed <id>=<sha>` names that commit, here and in `archive.ts`.
8. Once the intent is promoted or its PR is open, close out: run `node <skill-dir>/archive.ts <spec.json> built`, remove the scratch, worktree, and branch this run made, and report each ticket's `land.ts` outcome, the PR or promotion state, what is owed, and the next step.

## Landing by policy.afterCommit

- `promote`: pass `--promote`; on a resumed build with nothing left to commit, run `land.ts --promote` with no message.
- `pull-request`: open one PR through the `opening-prs` skill without asking; on a resumed build, open the PR through it when none is open. Then run `stamp.ts clear`.
- `unresolved`: ask the carbon unit which of those two to do.
- No policy: leave the branch pushed.
