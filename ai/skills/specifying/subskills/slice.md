# Slice

Cut the work into units, each sized for a ticket agent that starts with only the ticket.

1. Add units as vertical slices, each leaving the repo working with one more observable result, and a `dependsOn` edge to each unit it builds on. The first unit is the thinnest end-to-end path that reaches its real carbon units, behind the repo's existing feature flag when it has one, so their use tests the design before later units widen it. A unit that automates a step follows the unit whose manual path it automates. A layer on its own, such as types or a schema, joins the first slice that uses it. Ask the slice order and boundaries through `ask.md` where they could go more than one way.
2. Write each unit's contract: `reads` is what the ticket agent studies first, `changes` is every path it may touch, and `checks` are the commands specific to the unit that exit 0 once it is done; leave out the repo's bare typecheck, lint and test commands, which `build.md` runs for every ticket. At goal risk `medium` or above, a unit with no such command carries a `checksWaiver` saying why none proves it; prefer adding a script a reviewer can rerun. Write each check as one bare command on one line, free of shell operators, quotes and control characters.
3. Fit the reading budget. The validator sizes `reads` whole plus each `changes` path outside them and each `CHANGELOG*` file at no more than 20000 bytes, at four bytes per token against 50k tokens. A unit that splits one large file names it in `splits`, listed in both `reads` and `changes` beside the files its blocks move into, and the validator counts it at the same cap. Split a unit above it; where the smallest verifiable unit is still above it, keep that unit whole with a `budgetWaiver` saying why.
4. Set each unit's `serves` to the numbers of the goal criteria it makes true, at least one; the ticket carries those criteria, so its agent checks them instead of leaving them to the intent's verifier. A criterion about what an agent can do is served by every unit on its path, including the one granting that agent the permission and the prompt line.
5. Give each unit that carbon units outside the repo see a `bet`: the `assumption` it tests, the `signal` from real use that proves it, and the `rollback`, turning the flag off when one guards it. The ticket objective carries it.
6. Join each unit to every decision it enacts and every design node it builds with an `implements` edge; the ticket carries those decisions and that code once the design spec is deleted. Mark a decision that binds every unit `isConstraint`.
7. Give a unit that waits on an open question a `deferredBy` edge to it, and the same edge to every unit that depends on that unit.
8. For a finite set such as adapters or routes, list the source IDs in the goal's `inventory` before assigning tickets. Give each responsible unit a `covers` array of those IDs. Use a committed check against the source to catch additions and removals. A missing item must stay visible even if every ticket passes. Without an inventory, coverage counts criteria. Keep independent units separate when they can ship separately.
9. Set status `sliced`.

## Unit fields

```json
{ "id": "U2", "kind": "unit", "title": "Add the price column", "reads": ["src/export/csv.ts"], "changes": ["src/export/csv.ts"], "checks": [{ "run": "npm test -- export" }], "serves": [2] }
{ "from": "U2", "kind": "implements", "to": "D1" }
{ "from": "U2", "kind": "dependsOn", "to": "U1" }
{ "from": "U2", "kind": "deferredBy", "to": "Q1" }
```

Optional: `checksWaiver`, `budgetWaiver`, `splits`, `bet` (`{ assumption, signal, rollback }`). A `title` has at most 120 characters.

At `sliced` the validator also requires:

- Every criterion is served and every unit serves one; each unit has an `implements` edge and at least one `changes` path; each decision has a unit implementing it or `isConstraint: true`, and each design node has a unit, a `machine` one a unit whose `changes` lists its `at`.
- Paths are literal and relative to `repoRoot`, and a `reads` path exists or is in another unit's `changes`. Units whose `changes` overlap are ordered by `dependsOn`.
- Risk `low` allows one changed path beyond tests, changelogs and lockfiles. Above `low`, the graph holds a design node, and a `machine` one or a `lifecycle: "none"` decision.
- A changed UI file (the validator goes by markup, component, stylesheet and template extensions) needs `mockups` or a `mockup: "none"` decision at any risk.
