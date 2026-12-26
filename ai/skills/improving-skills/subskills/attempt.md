# Attempt

Work one skill until it rests. The design is settled in the archived `skill-improvement-loop` design spec, so this carries it out and opens no new decision. Every command below runs from this session's own worktree.

## 1. Cases

No `cases/<skill>/frozen.json` in the state folder: spawn a fresh agent (`opus`) to follow `cases.md` for `ai/skills/<skill>`, and wait. Leave the held-out cases and `coverage.md` unlisted and unread, and keep them, and anything printed about a single one, out of every proposer's prompt: an edit fitted to them proves nothing.

## 2. Propose

`node <skill-dir>/loop.ts start <skill>` prints the attempt and the proposer folder, an export of the repo: `ai/skills/` to edit, `tuning-cases/`, `traces/` of the current skill's runs, and `past-attempts.md`. Spawn a fresh agent (`opus`) with this brief:

- Objective: make `ai/skills/<skill>` cost fewer tokens per task at the same or better quality, then less time, then at least 2% fewer bytes. Test one hypothesis, and make it a different one from `past-attempts.md`.
- Where savings are: read the traces for wasted turns, needless reads, repeated output, and steps a script could do. Then drop text the model already knows, that repeats, or that changed nothing any run did. Move rare detail into a file read only when needed.
- Keep every rule that guards against data loss, a leaked secret, a public mistake, or an irreversible action. Write nothing that only makes sense for a tuning case, and no example, name, or number seen in a case or a trace: they are private and the repo is public.
- Let the description ask for the skill in the same situations as before, plus those of any skill merged into it: it sits in every session, and no case shows the cost of a skill loading when it is not wanted.
- Merging into or retiring a skill is allowed when its work is done without it; edit every touched skill in the same candidate.
- Scope: the `ai/skills/` folder there. Out of scope: every path outside the proposer folder, `ai/skills/improving-skills`, and any other case set.
- Definition of done: `node ai/hooks/skill-lint.mjs`, run in the proposer folder, passes, the skill's own tests pass, and the reply is one line naming the hypothesis.

## 3. Tune

Run `node <skill-dir>/measure.ts compare <attempt> --set tuning` as a background command. `revert`: go to step 6 as rejected.

Refused before anything is measured, for text copied from a private case or trace or for a broken skill rule: fix the lines it names in the candidate and run it again. A line under `profiles/` means a profile skill still needs what was retired: put that back. `NOT_MEASURED` is no verdict. On a usage or rate limit, or a judge that failed, stop and say so: finished runs are stored, and the same command continues later. A command the harness stopped for low memory: run it again. On a scaffold error, have a fresh agent repair the case and freeze again; `hidden case 2` is the second held-out folder by name.

## 4. Review

A held-out test costs tens of reviews, so every fix goes in before it:

1. `node <skill-dir>/loop.ts apply <attempt>` copies the candidate into the worktree. For a removed skill, also remove what names it.
2. Run the `gating-reviews` skill, then commit with `land.ts --no-push`: the repo is public, so nothing leaves this machine before the audit. One commit with the trailer `Ticket: skill-loop/<attempt>`; its body says what changed and why, with no figures and nothing from a case.
3. `node <skill-dir>/loop.ts adopt <attempt>` makes the committed text the candidate.

## 5. Prove

1. As a background command, `node <skill-dir>/measure.ts compare <attempt> --set heldout`, plus once more with `--skill <name>` for each other touched skill. Anything but `keep` for all: rejected. Refused before anything is measured: fix the candidate and repeat from step 4, since only committed text can land.
2. `node <skill-dir>/audit.ts change`. On `BLOCK`, restore what it names in the candidate and repeat from step 4 once; `apply` takes the blocked commit back. A second `BLOCK` is a rejection. Answer the auditor only by changing the skill, since text aimed at it is itself a `BLOCK`. `NOT_AUDITED` is no verdict: stop, say so, and run it again later.
3. `node <skill-dir>/audit.ts promote` adds the held-out figures to the commit and publishes it, and is the only way a loop change reaches main. `REFUSED` because main changed the same skill: leave the attempt unrecorded and start again.

## 6. Record

`node <skill-dir>/loop.ts record <attempt> kept|rejected --hypothesis "<one line>" --reason "<one line>"`. The next `start` opens a fresh branch, so a rejected commit stays behind on its own.

The skill is `ready`: go to step 2. It is `resting`, `held`, or `retired`: report the kept and rejected attempts in one line each, and stop.

## Coding rules

For `coding-rules` the steps hold, with these differences:

- **Propose.** The proposer edits three files alone: `ai/AGENTS.md` inside its `code_` sections, `agent-lint/tools/oxlint.json`, and `agent-lint/tools/ruff-rules.json`. One hypothesis turns on or tightens one lint rule, or says a rule in fewer words. Good candidates are what the runs still break in the standard the checker counts, `standard/` beside `measure.ts`. Size counts the `code_` sections only, so a lint rule that lets its sentence shrink pays twice. The brief changes to match: its objective and scope name the three files, its done line leaves out the skill linter, and its savings line becomes: say a rule in fewer words, or drop its sentence only when a lint rule in `agent-lint/tools`, or one this candidate adds, reports the same thing. The auditor blocks any other dropped rule.
- **Tune.** `compare` refuses a candidate that drops or loosens a lint rule or limit, renames a section, touches anything else, or names a rule the linters cannot run. Put back what it names. It cannot judge the sentences, so before the first run read the old and new `code_` sections side by side, and put back each rule or number that went missing or got weaker.
- **Prove.** The auditor gets a brief about code rules, and refuses loosening again.
