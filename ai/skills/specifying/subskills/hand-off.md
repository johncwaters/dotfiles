# Hand off

Turn a `challenged` design spec into a built intent, stopping where the carbon unit decides.

1. Reply as `SKILL.md` "Reply" says.
2. With an open question left, or a `critical` goal that touches secrets, auth, or irreversible data or machine operations, stop there; that goal's approval is the carbon unit's reply. Any other `critical` goal, such as a review or landing gate change, continues, since revert undoes it.
3. Keep without asking every `assumed` decision the challenge did not overturn and every changed design node whose code you wrote.
4. Settle each decision `challenge.md` step 2 overturned and each changed design node whose code the carbon unit chose in a round, keep or restore, with a question round through `ask.md`, since the challenge undid their own answer. A restore follows `challenge.md` step 5, and a changed answer resumes in `grill.md`. A kept overturn sets that decision's source to `decided`, keeping its `why`.
5. Once none is left, unless the carbon unit asked for the design spec alone, cut and build without asking. `node <skill-dir>/cut.ts <spec.json>` writes one intent, `<slug>.intent.json`, with a ticket per unit, beside the design spec, or names what to settle first. The session that wrote the design spec becomes the intent's one dedicated session and builds all of it: read `build.md`.
