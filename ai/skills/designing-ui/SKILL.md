---
name: designing-ui
description: "Guides the design process for any UI, personal or work: screens, user flows, error, empty, and quota states, and UI motion; the look comes from the project's taste. Use when building, styling, or reviewing UI, or to make a product feel premium, less generic, or past the AI look."
---

# Design

Polished screens are the floor every competitor reaches with the same tools. What reads as premium is evidence of care in the states nobody screenshots, rendered in the project's own taste.

Read the source of the whole flow in scope first, then work the steps in order. Each line of a step is a requirement to check against that flow, not background.

- **Building** runs steps 2 to 7 and the finish on the flow in scope.
- **On an existing screen**, step 1 runs first and its level sets the scope: heavy runs all of it, light fixes the local gap, none stops after reporting the evidence.
- **Reviewing** runs steps 1 and 2, then steps 4 to 7 and the finish's layout-shift run on the rendered UI, and reports each gap, every shift included, as one row:

```
screen | state | fix
```

Compare one change at a time at the same viewport, theme and content. Try a narrow desktop, a touch phone and a wide desktop. Check that distinguishing text and blockers survive selection, hover and keyboard focus. Verify that arriving content leaves targets in place, dismissal returns focus and a forced failure reaches the screen. A failed request without a visible outcome needs investigation. Prefer fewer wrong choices over faster completion.

## Step 1: Triage

On an existing screen, decide how much to change before changing anything. Name the decision the operator has to make. Walk it with empty, typical and busy fixtures. Include similar names, competing states and a late update. Record wrong choices, hidden actions and lost context before timing the task. Say which outcomes were observed and which are predictions. A stable grid can still clip every distinguishing name.

- **Heavy** when the task fails across screens or states. Revisit the shared pattern and walk every step.
- **Light** when a local change restores the decision. Keep unrelated choices intact.
- **None** when the task works and the review finds no concrete gap. Preserve the screen.

Name the level and its evidence to the carbon unit in one line before editing.

## Step 2: Taste

Resolve the look before writing any UI.

Use the project's brand tokens and DESIGN.md where available. Load a matching taste skill if one exists. When neither resolves the look, follow the existing interface or ask the carbon unit for a reference before building a new one. Treat visual preferences as starting points. Keep explicit requirements. When a default makes the task harder, compare a focused alternative with identical content, report the tradeoff and limit the exception to the affected context.

Name the resolved taste to the carbon unit in one line before writing code.

## Step 3: Theme scene

Write one sentence of physical scene first and let it pick dark or light: who uses this, where, in what light, in what mood. "Dashboard" forces nothing; "me checking a deploy on a laptop in a dim room at midnight" does.

If someone could guess the palette from the category name alone, rework the scene. A taste that fixes the theme already answered dark or light; say so and go on to the richness below.

Then name where the richness goes:

- **Moments**: one or two places that carry color, material, and detail, picked from what the product shows, like a chart whose colors each mean a series or a rendered object the product deals with. The chrome around them (navigation, buttons, borders, labels) stays quiet in the taste's neutrals and one accent.
- **Signature**: one small detail only this product would have, used the same way everywhere it appears.

Describe the character in concrete words. Clean, modern, sleek, minimal, and premium fit every template, so they decide nothing.

## Step 4: Answer back

Every action says what happened, how to take it back, what comes next.

Walk each action. A changed selection and the corresponding content can already confirm navigation. Add feedback where the outcome, next step or recovery is unclear. Explain partial success and what remains safe.

Keep failures beside the affected object. When an action removes it, put recovery in the surviving context and return focus on undo. Make recovery reachable by keyboard and touch. Use a modal only when the choice must block further work.

A design rationale naming a behavior the interface lacks is a gap. Check the rendered screen, not the rationale.

## Step 5: One product

The carbon unit sees screen eighty beside screen one; review the product that way. Use the flow end to end as a daily user would and list every spot where it stops feeling like the same product.

- **One pattern per situation.** Limits, empty lists, confirmations, and errors each get one component and one voice, reused on every screen that meets them. A new screen reuses the existing pattern for its situation before inventing one.
- **Specific copy.** Counts, dates, and names over generic lines: "2 of 2 sessions used, refreshes Nov 1" over "You've used all your sessions". Show real domain data or real empty states instead of invented numbers or vanity metrics.
- **Honest live dots.** Reserve status dots for genuinely live, real-time state, leaving scheduled rows, static items, and decorative `Live` pills plain.
- **Stable placement.** Navigation and primary actions stay where the carbon unit learned them; a move costs more time than anyone reports.
- **Readable prose.** Body lines run 65 to 75 characters.

## Step 6: Break it

The worst moments decide whether the carbon unit stays, and a failure handled well can leave them happier than if nothing broke.

Force each of these in the flow in scope and design what appears:

- Network drops mid-flow.
- A submit or payment fails halfway.
- Every list and dashboard holds zero data.
- Permission denied, session expired, a rate or quota limit hit.

Each failure state carries:

- **The plain cause**, in the carbon unit's words.
- **The way out** as a control inside the message: retry, check the balance, contact support.
- **What is safe**: nothing charged, draft kept, data intact.

Empty and failure states get the same craft as success screens; any moment of delight belongs here first.

## Step 7: Motion

Follow the `animating` skill's [in-app](../animating/subskills/in-app.md) rules for anything that moves in the UI.

## Finish

Finish when each step has walked the whole flow in scope and every gap has a fix or a named reason to leave it, then:

1. Where a browser can run, read [layout-shift](references/layout-shift.md), then serve the flow and run `layout-shift.mjs` through every state in scope, step 6's failures included, until it exits 0 with zero shifts. Reserve space for late content, keep controls a fixed size, and set `scrollbar-gutter: stable` on expanding containers so appearing scrollbars keep content aligned and rounded corners clean, browser or not; with no browser, report the run as not done.
2. In each kind of repeated item (a card, a row, a list entry), count the distinct left edges its text starts on and the actions always visible. Keep one of each; remove every extra or name the reason it stays.
3. Template check: swap in a competitor's product name. A screen that still fits gets pushed further in its copy, its moments, and its signature detail.

## Scripts

- `scripts/layout-shift.mjs`: walks the served flow in Chromium and reports every layout shift.
