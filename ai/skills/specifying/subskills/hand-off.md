# Hand off

Turn a `challenged` design spec into a built intent, stopping where the carbon unit decides.

1. Reply as `SKILL.md` "Reply" says, and when a Display pane is available, surface the spec's `assumed` decisions and any rebutted `simplify` cuts there too.
2. With an open question left, stop there. A goal at any risk goes on to cut and build.
3. Keep without asking every `assumed` decision within the carbon unit's requested scope that the challenge did not overturn and that did not rebut a `simplify` cut, and every changed design node whose code you wrote.
4. Settle with a question round through `ask.md` (even with rounds off for the first two): each `assumed` decision that adds unrequested feature scope or survives by rebutting a `simplify` cut, each decision `challenge.md` step 2 overturned, and each changed design node whose code the carbon unit chose in a round (keep or restore). A restore follows `challenge.md` step 5, and a changed answer resumes in `grill.md`. A kept overturn or confirmed `assumed` decision sets that decision's source to `decided`, keeping its `why`.
5. Once none is left, unless the carbon unit asked for the design spec alone, cut and build without asking. `node <skill-dir>/cut.ts <spec.json>` writes one intent, `<slug>.intent.json`, with a ticket per unit, beside the design spec, or names what to settle first. The session that wrote the design spec becomes the intent's one dedicated session and builds all of it: read `build.md`.
