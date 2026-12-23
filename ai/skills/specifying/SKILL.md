---
name: specifying
description: "Turns a feature request into a design spec: a validated JSON graph of decisions and ticket-sized units, settled on research and challenged. Use for /specifying, \"spec this\", \"sharpen this\", \"grill me on this\", and before the first edit of any change that involves a choice, per spec_first."
---

# Spec

Settle a feature's hidden decisions on research, leaving the carbon unit only the contested, irreversible, or critical ones.

Terms: design spec, sketch, branch, question round, decision, design node, open question, unit of work, contract, ticket, intent, challenge stamp. Defined in `~/.dotfiles/GLOSSARY.md`; open it only for a term these files leave unclear.

**Input.** The feature in the carbon unit's words and the repo in the working directory.

**Output.** A design spec at `~/.agents/specs/<repo>/<slug>.json` with status `challenged`, its intent file beside it, and the intent built.

**Paths.** `<skill-dir>` is the directory you loaded this SKILL.md from; the scripts and `subskills/` live there, whichever agent runs the skill.

## Subskills

Read each file under `subskills/` as you reach it.

| Order | Subskill | Status it sets | The graph then holds |
|-------|----------|----------------|----------------------|
| 1 | `sketch.md` | `sketch` | one goal with its problem, and a branch per guess |
| 2 | `grill.md` | `grilled` at risk `low`, else none (stays `sketch`) | zero branches |
| 3 | `design.md` | `grilled` | design nodes with every branch closed |
| 4 | `slice.md` | `sliced` | vertical units with full contracts, every decision and design node implemented or a constraint |
| 5 | `challenge.md` | `challenged` | the challenge stamp |

Every question round runs through `subskills/ask.md`.

An existing design spec resumes at the subskill after its status. A `challenged` one resumes in `grill.md` when the carbon unit brings the answer to an open question.

## Design spec graph

```json
{
  "status": "sliced",
  "request": "let me export my deck as csv",
  "repoRoot": "/home/me/Projects/decks",
  "nodes": [
    { "id": "G1", "kind": "goal", "text": "A deck exports to a CSV file from the deck page.", "risk": "low", "criteria": ["The exported CSV contains the deck names, sets, and quantities.", "The exported CSV carries a price per row when pricing is licensed."] },
    { "id": "N1", "kind": "nonGoal", "text": "Importing a CSV." },
    { "id": "D1", "kind": "decision", "question": "Which columns?", "answer": "Name, set, quantity.", "why": "Matches what trading sites import.", "source": "decided" },
    { "id": "D2", "kind": "decision", "question": "Where is the CSV built?", "answer": "In the export module.", "why": "It already streams the JSON export.", "source": "read", "evidence": "src/export/index.ts:14" },
    { "id": "Q1", "kind": "openQuestion", "question": "Is price a column?", "settledBy": "The pricing provider's license terms." },
    { "id": "I1", "kind": "design", "layer": "program", "title": "CSV writer", "at": "src/export/csv.ts", "code": "type CsvRow = { name: string; set: string; quantity: number };\nexport function writeDeckCsv(deck: Deck, out: Writable): Promise<void>;" },
    { "id": "U1", "kind": "unit", "title": "Add the CSV writer", "reads": ["src/export/"], "changes": ["src/export/csv.ts"], "checks": [{ "run": "npm test -- export" }], "serves": [1] },
    { "id": "U2", "kind": "unit", "title": "Add the price column", "reads": ["src/export/csv.ts"], "changes": ["src/export/csv.ts"], "checks": [{ "run": "npm test -- export" }], "serves": [2] }
  ],
  "edges": [
    { "from": "U1", "kind": "implements", "to": "D1" },
    { "from": "U1", "kind": "implements", "to": "D2" },
    { "from": "U1", "kind": "implements", "to": "I1" },
    { "from": "U2", "kind": "implements", "to": "D1" },
    { "from": "U2", "kind": "dependsOn", "to": "U1" },
    { "from": "U2", "kind": "deferredBy", "to": "Q1" }
  ]
}
```

The fields and rules below are the whole contract up to `sliced`, so write the graph from them, without opening `lib/graph.ts` (55 KB); a denial or `validate.ts` names any rule you miss, with its fix. No text field may be empty, `?` marks an optional one, and an unknown field is refused.

| Kind | Id | Fields beside `id` and `kind` |
|------|----|-------------------------------|
| `goal` | `G1`, exactly one | `text`, `problem` and `upstream` (both required at `sketch`), `risk?` (`low`, `medium`, `high`, `critical`), `criteria?` (1 to 12 strings) |
| `nonGoal` | `N1` | `text` |
| `branch` | `B1` | `question`, `leaning`, `upstream` |
| `decision` | `D1` | `question`, `answer`, `why`, `source` (`decided` by the carbon unit, `read` from a source, `assumed` on your recommendation), `evidence` (required for `read` and `assumed`), `isConstraint?` (boolean), `lifecycle?: "none"`, `mockup?: "none"` |
| `openQuestion` | `Q1` | `question`, `settledBy` |
| `design` | `I1` | `title`, `layer` (`behavior`, `architecture`, `program`, `machine`), `code` (optional on `machine`), `at` (one path, required on `program` and `machine`), `states` and `transitions` (`machine` only), `mockups?` (`behavior` only: existing absolute `.html` paths) |
| `unit` | `U1` | `title` (at most 120 characters), `reads`, `changes`, `checks` (`[{ "run": "<command>" }]`), `serves`, `checksWaiver?`, `budgetWaiver?`, `splits?`, `bet?` (`{ assumption, signal, rollback }`) |

- **Top level**: `status`, `request`, `repoRoot` (an existing absolute path), `nodes`, `edges`, `reviewGate?` (`gating-reviews`), and, at `challenged` only, `challengeLedger`, `challengeStamp`, `challengedUnitIds`.
- **Edges**: `blocks` branch to branch, `implements` unit to decision or design, `dependsOn` unit to unit, `deferredBy` unit to open question; no duplicates, and no cycles in `blocks` or `dependsOn`.
- **Citations**: `evidence` and `upstream` hold a `path.ext:line`, the sha of a commit in `repoRoot`, a fetched page's URL, or a backticked command with its arguments. `upstream` may be `none: <reason>` instead, the reason two words or more. The answer of a `read` decision citing a repo line names only identifiers `repoRoot` already contains.
- **Machine**: at least two distinct `states`, the initial one first, every other reachable from it through `transitions`, and every state a transition names declared.
- **From `grilled`**: zero branches.
- **At `sliced`**: every criterion is served and every unit serves one; each unit has an `implements` edge and at least one `changes` path; each decision has a unit implementing it or `isConstraint: true`, and each design node has a unit, a `machine` one a unit whose `changes` lists its `at`. Paths are literal and relative to `repoRoot`, and a `reads` path exists or is in another unit's `changes`. Units whose `changes` overlap are ordered by `dependsOn`. Risk `low` allows one changed path beyond tests, changelogs and lockfiles. Above `low`, the graph holds a design node, and a `machine` one or a `lifecycle: "none"` decision; a changed UI file needs `mockups` or a `mockup: "none"` decision at any risk.

The `validate-spec.mjs` write hook runs these checks for the graph's status on each write. Its denial names each rule and the fix; apply them and write again.

## Cut and build

A `challenged` design spec with every open question answered cuts into one intent, a ticket per unit:

```
node <skill-dir>/cut.ts <spec.json>
```

It writes `<slug>.intent.json` beside the design spec, or names what to settle first. The session that wrote the design spec becomes the intent's one dedicated session and builds all of it: read `subskills/build.md`.

## Hand off

1. Show the `tree` rendering, then reply with the path, the goal's problem, criteria, and risk with the signal that set it, every open question with the units it defers, every `assumed` decision, and every budget waiver.
2. With an open question left, or a `critical` goal that touches secrets, auth, or irreversible data or machine operations, stop there; that goal's approval is the carbon unit's reply. Any other `critical` goal, such as a review or landing gate change, continues, since revert undoes it.
3. Keep without asking every `assumed` decision the challenge did not overturn and every changed design node whose code you wrote.
4. Settle each decision `challenge.md` step 2 overturned and each changed design node whose code the carbon unit chose in a round, keep or restore, with a question round through `ask.md`, since the challenge undid their own answer. A restore follows `challenge.md` step 5, and a changed answer resumes in `grill.md`. A kept overturn sets that decision's source to `decided`, keeping its `why`.
5. Once none is left, unless the carbon unit asked for the design spec alone, cut and build without asking.

## Scripts

- `validate.ts`: `node <skill-dir>/validate.ts <spec.json>` runs the same graph checks the write hook runs, at any status.
- `render.ts`: `node <skill-dir>/render.ts <spec.json> tree|design` draws the graph; `tree` also reads an archive's structure.
- `cut.ts`: `node <skill-dir>/cut.ts <spec.json>` cuts a `challenged` design spec into its intent file, or names what to settle first.
- `archive.ts`: `node <skill-dir>/archive.ts <spec.json> built|abandoned` archives a design spec and its intent file.
- `report.ts`: `node <skill-dir>/report.ts` lists archived specs with landed tickets and sweeps specs idle 14 days as abandoned; `--challenge` instead prints, per archive month, each challenge lane's applied rate, the rebuttal rate, and overturns restored, and sweeps nothing.
