---
name: applying-house-style
description: "Applies the carbon unit's own UI taste to personal projects (sites, dashboards, tools, artifacts, glimmervoid, hud), the taste designing-ui resolves to there. Use for building, styling, or reviewing that UI, \"my style\", a house style, or a saved reference look. Not for PostHog product UI."
---

# House style

The style is still being found, so it is a set of references to pull from, not one fixed look. The `designing-ui` skill owns process (theme scene, states, motion); this skill owns the look.

## Pick a reference

This skill is reached through the `designing-ui` skill's taste step. Choose one reference below and use it for the whole UI.

| Reference | Pull it for |
|---|---|
| [ascii-terminal](references/ascii-terminal.md) | Tools, dashboards, personal sites; monospace, bracketed controls, one ink |
| [portfolio](references/portfolio.md) | Anything carrying the carbon unit's own brand; dark navy, red-to-pink, terminal-window cards |

## Laws for every reference

### Typography

- The house monospace is CommitMono, the face `fonts/install.sh` puts on every machine. Self-host it as woff2 and disclose any fallback to a system mono. Its licensing is settled: SIL OFL 1.1, (c) 2023 Eigil Nikolajsen, no Reserved Font Name, verbatim text in `fonts/OFL.txt`. Converting the dotfiles `.otf` files to woff2 (fontTools `flavor = 'woff2'` plus brotli) and bundling them in any app is allowed, provided that licence file ships beside the fonts; sell it only bundled with something else. Glimmervoid's `assets/fonts/` is the worked example.
- Give identity, supporting context and machine output distinct roles. Keep the name readable before spending space on metadata. Compare all-mono with proportional interface text and mono output when wrapping hides distinctions. Choose by readable names and selection errors on matched fixtures.

### Screens

- Start empty and failure states with one heading, a plain sentence and a way forward. Add detail when it changes the next action or explains what is safe.
- Keep comparable fields aligned in repeated rows. Use another text style only when it clarifies a role.
- Prefer feedback beside the changed object. A notice in the surviving list can offer Undo after removal. Keep important recovery actions available after a timed notice disappears.

### Absolute bans

Match and refuse; rewrite the element with different structure.

- Side-stripe borders: a colored `border-left`/`border-right` over 1px as an accent on cards, list items, callouts, or alerts.
- Gradient text: `background-clip: text` over a gradient.
- Decorative glassmorphism.
- The hero-metric template: big number, small label, supporting stats, gradient accent.
- Identical card grids: same-size cards of icon plus heading plus text, repeated.
- Stacked text tiers: a heading with a subtitle, a hint, a status line, and a caption under it, each in its own size or color.
