# Job: threat model

Goal: map what can go wrong in the target path, so later jobs know what to prove.

1. Read the target path: its entry points, who reaches each one (unauthenticated, any signed-up user, staff), what each trusts, and the code it lives in.
2. Write `threat-model.md` in the audit directory: one section per element (what it is, who reaches it, what it trusts, `path:line`), then one entry per threat with a title (who does what to which asset, through where), a rationale citing `path:line`, the goal (what the attacker gains), and an oracle fixed in advance (the observation that would prove it).
3. A threat the code already shows reachable becomes a finding in `findings/<id>.json` with `title`, `summary`, `locations`, `reproduction`, `impact_class` and `access`, following the severity-rating text below.

Write hypotheses and facts about the code as it is today, without logs of what you checked.
