---
name: cleaning-ai-slop
description: Cleans AI-generated code slop with a regression-safe, deletion-first workflow. Use when the carbon unit says deslop, anti-slop, or AI slop, or asks to clean up code that feels bloated, repetitive, over-abstracted, weakly tested, or bolted on. Bounded cleanup, not feature work.
---

# AI Slop Cleaner

Simplify working code without changing what callers, carbon units, and stored data see. Types, branches, files, and helpers are free to reshape. Not for feature work, a broad redesign, a generic refactor with no simplification or anti-slop intent, or behavior too unclear to protect with tests or a concrete check.

`~/.claude/AGENTS.md`'s `<reuse_before_create>`, `<scope_boundary>`, and `<research_not_assume>` govern here. What a cleanup needs from them is below; search that file only for a question left open.

## Bounds

- Stay inside the requested files or feature area. A caller's file list stays fixed: name slop found outside it, such as a repeat of the same logic, in the report and leave it alone.
- Change output only when the carbon unit asks, or to fix a wrong output the cleanup exposes at its source inside the bounds, named in the report.
- Prefer deletion over addition, and an existing helper, searched for by behavior and synonym, over a new one. Add a dependency only when the carbon unit explicitly requests it.
- Fix a failing gate at its root cause or back out the risky cleanup, leaving every check switched on.
- Keep diffs small, reversible, and smell-focused, and limit each edit set to related refactors.

## Workflow

1. **Protect behavior.** Before editing, read the scoped files, their callers, their tests, and the repo's instruction file, small ones together in one command, and run the covering tests. Where tests miss an output you will touch, state how you will check it, such as old against new code on the same inputs.

2. **Classify, then edit one smell-focused pass at a time**, safest deletion before riskier consolidation: dead code; then duplication, abstraction, boundaries, and bolted-on shape; then naming and error handling; then low-value tests. Re-run targeted verification after each pass.
   - **Dead code**: unused code, unreachable branches, stale flags, debug leftovers. Before deleting a path that production could still reach, check the repo's telemetry read-only if a tool for it is connected, and keep that data out of the diff and commit message.
   - **Duplication**, **needless abstraction** (pass-through wrappers, speculative indirection, single-use helper layers), and **boundary violations** (hidden coupling, misplaced responsibilities, wrong-layer imports or side effects).
   - **Bolted-on shape**: a feature layered onto older code, such as a special-case branch beside an existing dispatch, a near-copy file or component for one variant, a flag repeating a type, an optional parameter only one caller passes, or a second system for an owned concern. Reshape the existing types, dispatch, and systems as if the feature had been in the original design, delete the workaround, and grep for its symbols. A bug fix is not this class; it stays the smallest change that fixes it.
   - **Naming and error handling** that hides intent or failure.
   - **Low-value tests**: ones that restate the code, pin its details, mock the unit under test, snapshot output, or only prove a removed workaround survived.
   - **Comments**, in code the session-start `Repo ownership:` line marks owned, when the carbon unit asks for a comment audit: delete one that restates the code, reshape the code a workaround comment explains and drop it, and move a real decision to an ADR or the nearest AGENTS.md. Code marked foreign keeps its comments.

3. **Verify.** Regression tests stay green; run the lint, typecheck, unit, integration, static, and security checks the repo has for the touched area.

4. **Report** changed files, simplifications (what went or stayed, and why), the verification run and its result, output changes (each wrong output fixed, or left because its source is outside the bounds, naming that source), and remaining risks.
