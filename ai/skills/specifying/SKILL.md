---
name: specifying
description: "Turns a feature request into a design spec: a validated JSON graph of decisions and ticket-sized units, settled on research and challenged. Use for /specifying, \"spec this\", \"sharpen this\", \"grill me on this\", and before the first edit of any change that involves a choice, per spec_first."
---

# Spec

Settle a feature's hidden decisions on research, leaving the carbon unit only the contested or irreversible ones.

**Input.** The feature in the carbon unit's words and the repo in the working directory.

**Output.** A design spec at `~/.agents/specs/<repo>/<slug>.json` with status `challenged`, its intent file beside it, and the intent built.

Terms: design spec, sketch, branch, question round, decision, design node, open question, unit of work, contract, ticket, intent, challenge stamp. Defined in `~/.dotfiles/GLOSSARY.md`; open it only for a term these files leave unclear.

`<skill-dir>` is the directory you loaded this file from.

## Subskills

| Order | Subskill | Status it sets | The graph then holds |
|-------|----------|----------------|----------------------|
| 1 | `sketch.md` | `sketch` | one goal with its problem, and a branch per guess |
| 2 | `grill.md` | `grilled` at risk `low`, else none (stays `sketch`) | zero branches |
| 3 | `design.md` | `grilled` | design nodes with every branch closed |
| 4 | `slice.md` | `sliced` | vertical units with full contracts |
| 5 | `challenge.md` | `challenged` | the challenge stamp |
| 6 | `hand-off.md` | none | the intent, cut and built through `build.md` |

An existing design spec resumes at the subskill after its status. A `challenged` one resumes in `grill.md` when the carbon unit brings the answer to an open question.

Each turn re-reads the whole context, so batch the work:

- **Read in one turn**: every file in `<skill-dir>/subskills/` the request spans up to `slice.md`, the repo files and history they need, any outside lookup, the listing of `~/.agents/specs/<repo>/`, and, on a resume, the design spec through your file-read tool, since the edit tool can refuse a file only the shell has shown. `challenge.md` and `hand-off.md` are read together when you reach them, `build.md` after the cut.
- **Write and check in one turn**: send the edits that write the design spec, the last one raising `status`, and `node <skill-dir>/render.ts <spec.json> tree` as calls of one reply. It validates first: a first line `Valid at status <status>` is the whole check, and anything else lists the errors to fix.

## Questions

Rounds are off unless the carbon unit asks for them ("grill me", "ask me"); ending one early turns them off. With rounds off, leave `ask.md` closed and ask nothing during sketch, grill, design, and slice: wherever a subskill asks through it, research the question and close it on its recommendation as an `assumed` decision whose `evidence` cites the sources, take the named review gate or `gating-reviews`, then proceed to hand off. A question whose sources disagree or whose choice cannot be undone stays open, and `hand-off.md` step 4 still runs one confirmation round through `ask.md` for any `assumed` decision that adds unrequested feature scope or survives by rebutting a `simplify` cut. With rounds on, every round runs through `subskills/ask.md`.

Recommend the option with the best design: a migration, extra files or a larger edit is a cost listed on that option, and the recommendation still goes to the best design. An interface the repo owns, such as a schema, a contract or a tool's input, sits above every option that copes with what its callers send: changing it is the change-at-the-source option, and the code that option rewrites counts as the thing to change, with its current shape weighing nothing against the change.

## Design spec graph

```json
{
  "status": "sketch",
  "request": "let me export my deck as csv",
  "repoRoot": "/home/me/Projects/decks",
  "nodes": [
    { "id": "G1", "kind": "goal", "text": "A player takes a deck out of the app in one step.", "problem": "Players retype each deck to sell it on a trading site.", "upstream": "none: no export exists yet" },
    { "id": "N1", "kind": "nonGoal", "text": "Importing a deck." },
    { "id": "D1", "kind": "decision", "question": "Where is the export built?", "answer": "In the export module.", "why": "It already streams JSON.", "source": "read", "evidence": "src/export/index.ts:14" },
    { "id": "B1", "kind": "branch", "question": "Which format?", "leaning": "CSV, as requested.", "upstream": "src/export/index.ts:14" },
    { "id": "B2", "kind": "branch", "question": "Which columns?", "leaning": "Name, set, quantity.", "upstream": "none: the file is new" }
  ],
  "edges": [{ "kind": "blocks", "from": "B1", "to": "B2" }]
}
```

These rules, with the `design` fields in `design.md` and the `unit` fields in `slice.md`, are the whole contract, so write the graph from them, without opening `lib/graph.ts` (55 KB). No text field may be empty, `?` marks an optional one, and an unknown field is refused.

| Kind | Id | Fields beside `id` and `kind` |
|------|----|-------------------------------|
| `goal` | `G1`, exactly one | `text`, `problem` and `upstream` (both required at `sketch`), `risk?` (`low`, `medium`, `high`, `critical`), `criteria?` (1 to 12 strings), `inventory?` (unique item IDs, see `slice.md`) |
| `nonGoal` | `N1` | `text` |
| `branch` | `B1` | `question`, `leaning`, `upstream` |
| `decision` | `D1` | `question`, `answer`, `why`, `source` (`decided` by the carbon unit, `read` from a source, `assumed` on your recommendation), `evidence` (required for `read` and `assumed`), `isConstraint?` (boolean), `lifecycle?: "none"`, `mockup?: "none"` |
| `openQuestion` | `Q1` | `question`, `settledBy` |

- **Top level**: `status`, `request`, `repoRoot` (an existing absolute path), `nodes`, `edges`, `reviewGate?` (`gating-reviews`), and, at `challenged` only, `challengeLedger`, `challengeStamp`, `challengedUnitIds`.
- **Edges**: `blocks` branch to branch, `implements` unit to decision or design, `dependsOn` unit to unit, `deferredBy` unit to open question; no duplicates, and no cycles in `blocks` or `dependsOn`.
- **Citations**: `evidence` and `upstream` hold a `path.ext:line`, the sha of a commit in `repoRoot`, a fetched page's URL, or a backticked command with its arguments. `upstream` may be `none: <reason>` instead, the reason two words or more. The answer of a `read` decision citing a repo line names only identifiers `repoRoot` already contains.
- **From `grilled`**: zero branches.

The `validate-spec.mjs` write hook runs the checks for the graph's status on each file-tool write. A denial names each rule and the fix; apply them all and write again.

## Reply

Whether the run stops early or reaches the hand off, show the `tree` rendering, then the path, the goal's problem, criteria, and risk with the signal that set it, every open question with the units it defers, every `assumed` decision, and every budget waiver.

## Scripts

- `render.ts`: `node <skill-dir>/render.ts <spec.json> tree|design` validates, then draws the graph; `tree` also reads an archive's structure.
- `validate.ts`: `node <skill-dir>/validate.ts <spec.json>` runs the checks alone.
- `cut.ts`: writes the intent file, as `hand-off.md` shows.
- `coverage.ts`: run after integration to check inventory against the parent tree, as `build.md` shows.
- `archive.ts`: `node <skill-dir>/archive.ts <spec.json> built|abandoned` archives a design spec and its intent file.
- `report.ts`: lists archived specs with landed tickets and sweeps specs idle 14 days as abandoned; with `--challenge`, prints per archive month each challenge lane's applied rate, the rebuttal rate, and overturns restored, and sweeps nothing.
