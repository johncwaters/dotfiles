# Design

Settle the design as code before any is written.

1. Draft design nodes from the decisions and the code they touch, one per piece a reviewer judges on its own:
   - `behavior`: the desired flow as a walkthrough.
   - UI mockups, whenever a unit changes a UI file, at any risk: build one HTML page per alternative, its screen states labelled inside it, from the project's own components with relative asset paths and filled with real content, its longest and messiest samples included, since invented samples hide what breaks; save them under `~/.agents/specs/<repo>/<slug>.mockups/`, show the alternatives of one question in one Glimmervoid `display` view, a `page` element each and at most 4, the next question in its own view, and record their absolute paths as `mockups` on a `behavior` design, with where the content came from as `mockupContent`. With rounds on, the round asks one question against each view; with rounds off, still build and show them, take the recommended alternative as `assumed`, and continue without waiting. Only with no Display pane in the session, or a UI file change nobody can see, write a decision with `mockup: "none"` saying which.
   - `architecture`: the components, the contracts between them, and the data model.
   - `program`: types, function signatures, the call graph, and pseudocode for logic a signature leaves open, each with `at` naming its file.
   - `machine`: each lifecycle the feature adds or changes (a status, mode, or phase, or booleans that together encode one): `states` with the initial state first, `transitions` as `[from, event, to]`, and `at`, the one module that writes it. A spec above low risk with no lifecycle carries a decision with `"lifecycle": "none"` saying why.
   Write code in the repo's language, and pseudocode where that language adds only noise.
2. Each place the design could go more than one way is a branch; ask it through `ask.md`.
3. Once those branches close, set status `grilled` and continue to `slice.md`.

## Design node fields

```json
{ "id": "I1", "kind": "design", "layer": "program", "title": "CSV writer", "at": "src/export/csv.ts", "code": "type CsvRow = { name: string; set: string; quantity: number };\nexport function writeDeckCsv(deck: Deck, out: Writable): Promise<void>;" }
```

- `title`, `layer`, and `code` (optional on `machine`); `at`, one path, required on `program` and `machine`; `states` and `transitions` on `machine` only; `mockups?` on `behavior` only, existing absolute `.html` paths, and beside it the required `mockupContent`, a citation in the forms `evidence` takes or `none: <reason>`.
- A `machine` has at least two distinct `states`, every one after the first reachable from it through `transitions`, and every state a transition names declared.
