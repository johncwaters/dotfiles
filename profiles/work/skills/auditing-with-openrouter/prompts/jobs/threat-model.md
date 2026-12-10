# Job: threat model

Goal: map what can go wrong in the target path, so later jobs know what to prove.

1. Read the target path: its entry points, who reaches each one (unauthenticated, any signed-up user, staff), what each trusts, and the code it lives in.
2. Write `threat-model.md` in the audit directory: one section per element (what it is, who reaches it, what it trusts, `path:line`), then one entry per threat with a title (who does what to which asset, through where), a rationale citing `path:line`, the goal (what the attacker gains), and an oracle fixed in advance (the observation that would prove it).
3. Write every threat, reachable or not, as `findings/T<n>.json` (T1, T2, …), a JSON object with `id` (the file name without `.json`), `title`, `summary` (the rationale), `goal`, `reproduction` (the oracle), `locations` (an array of `path:line` or `path:start-end`, relative to the target repository), and `status` (`reachable` when the code already shows it, otherwise `hypothesis`). Each file feeds one proof job, so a file missing `id` or `title` is skipped.

Write hypotheses and facts about the code as it is today, without logs of what you checked.
