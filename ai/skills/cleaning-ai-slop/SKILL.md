---
name: cleaning-ai-slop
description: Cleans AI-generated code slop with a regression-safe, deletion-first workflow. Use when the carbon unit says deslop, anti-slop, or AI slop, or asks to clean up code that feels bloated, repetitive, over-abstracted, weakly tested, or bolted on. Bounded cleanup, not feature work.
---

# AI Slop Cleaner

Simplify working code without changing its observable output: what callers, carbon units, and stored data see. Types, branches, files, and helpers are free to reshape. Not for feature work, a broad redesign, a generic refactor with no simplification or anti-slop intent, or behavior too unclear to protect with tests or a concrete check.

Reuse, scope, and failing gates follow `~/.claude/AGENTS.md`'s `<reuse_before_create>`, `<scope_boundary>`, and `<research_not_assume>`. When those sections are not already in context, search the file for the one you need instead of printing all of it.

## Bounds

- Stay inside the requested files or feature area. A caller's file list stays fixed: name slop found outside it, such as a repeat of the same logic, in the report and leave it alone.
- Change output only when the carbon unit asks, or to fix a wrong output the cleanup exposes at its source inside the bounds, named in the report.
- Prefer deletion over addition, and an existing helper over a new one. Add a dependency only when the carbon unit explicitly requests it.
- Fix a failing gate at its cause or back out the risky cleanup, leaving every check switched on.
- Keep diffs small, reversible, and smell-focused, and limit each edit set to related refactors.

## Workflow

1. **Protect behavior.** Read the scoped files, their callers, and their tests together, and run the covering tests before editing. Where they miss an output you will touch, state how you will check it, such as comparing old and new code on the same inputs.

2. **Classify, then edit one smell-focused pass at a time**, safest deletion before riskier consolidation: dead code; then duplication, abstraction, boundaries, and bolted-on shape; then naming and error handling; then low-value tests. Re-run targeted verification after each pass.
   - **Dead code**: unused code, unreachable branches, stale flags, debug leftovers. Before deleting a path that production could still reach, check the repo's telemetry read-only when a tool for it is connected (PostHog, logs, error tracking), and keep that data out of the diff and commit message.
   - **Duplication**: repeated logic, copy-paste branches, redundant helpers.
   - **Needless abstraction**: pass-through wrappers, speculative indirection, single-use helper layers.
   - **Boundary violations**: hidden coupling, misplaced responsibilities, wrong-layer imports or side effects.
   - **Bolted-on shape**: a feature layered onto code built before it, such as an `if (newKind)` branch in code that already dispatches on kind, a near-copy file or component for one variant, a flag repeating what a type already says, an optional parameter only one caller passes, or a second system beside one that already owns the concern. Reshape the existing types, dispatch, and systems to what they would be had the feature been in the original design, delete the workaround, and grep its removed symbols for leftovers. A bug fix is not this class; it stays the smallest change that fixes it.
   - **Naming and error handling** that hides what the code does or what failed.
   - **Low-value tests**: ones that restate the code, pin its details, mock the unit under test, snapshot output, or only prove a removed workaround survived.
   - **Comments**, in code the session-start `Repo ownership:` line marks owned, when the carbon unit asks for a comment audit: sort each existing comment into delete (it restates the code), redesign (it explains a workaround, so reshape the code and drop it), or record (a real decision, moved to an ADR or the nearest AGENTS.md). Code marked foreign keeps its comments.

3. **Verify.** Keep regression tests green, and run the lint, typecheck, unit and integration tests, and static or security checks the repo has for the touched area.

4. **Report** changed files, simplifications (what went or stayed, and why), the verification run and its result, output changes (each wrong output fixed, or left for a source outside the bounds, and that source), and remaining risks.
