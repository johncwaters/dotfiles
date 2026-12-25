---
name: composing-social-images
description: "Composes social media images and short UI clips from real repo assets and HTML/CSS, with no AI generation. Use for Instagram posts, stories or carousels, OG images, link cards, X/LinkedIn/Bluesky/Pinterest graphics, launch graphics, GitHub previews, YouTube thumbnails, or a clip of UI behavior."
---

# Social images

Use only real project assets, excluding stock imagery and generated art. Dependencies live in this skill directory and are installed by `ai/install.sh`.

1. Inventory the project's `brand-bible/` (color, typography, logo, `shape.yaml`, and each file's misuse list) when present, else DESIGN.md/DESIGN.json frontmatter; then theme tokens, logos and licensed font files. Map canvas/background to `background`, card/inset to `surface`, heading text to `ink`, primary to `accent`, and text on primary to `accentInk` in `marketing/social/brand.json` ([shape](templates/brand.example.json)). Dark brands stay dark. A template that breaks a shape or misuse rule, a glow or an untinted shadow included, is a defect to fix before rendering. If no brand exists, resolve taste through the `designing-ui` taste step and map it to these roles; use neutral defaults only when no taste resolves, and tell the carbon unit which.
2. A system font stack is not a font asset. Fetch the OFL webfont from `@fontsource/<family>` on npm or the foundry's release into `marketing/social/fonts/`; keep its license beside it and point brand.json at the files and their actual weights. Code blocks use an optional `mono` role, so give code-heavy brands a monospace font file there. Keep branded renders on their supplied font assets, with machine-font fallback excluded.
3. Prefer the project's own deterministic screenshot tooling: an isolated instance plus replayed or fixture data. If unavailable, extract representative frames from committed demo media. Record the path used. Capture only real UI.
   Capture at 2x or crop less; scale images only downward; render.mjs caps image enlargement at 1.25x output pixels.
4. Copy the selected templates into `marketing/social/templates/`, keeping each `<html data-template="...">` kind even when renaming; validation rules follow that kind, not the file name. Asset and code paths are relative to the manifest and stay inside its git top-level, or inside the manifest's folder when it is in no git repo, so a scratch folder needs no `git init`; there, a code excerpt may not be a dotfile. Use README/PRODUCT/CHANGELOG wording for claims; use only evidenced numbers, testimonials and carbon unit counts. Stat figures require a cited repo fact in `source`. Release version, date and highlights come from CHANGELOG or release notes.
5. Write `marketing/social/manifest.json`. One hook belongs on an image; longer copy belongs in the post caption. Use `carousel.html` throughout a set for structural continuity; slide 1 is the hook. It accepts `items` and `code`/`command`. When a CTA must use `code.html`, keep its matching carousel frame and the same placement, slide pair, margins and type ramp.

```json
{
  "brand": "brand.json",
  "shots": [{
    "template": "templates/carousel.html",
    "placement": "instagram-portrait",
    "out": "out/review/launch-1.png",
    "alt": "Describe the image for publication.",
    "source": "README.md, opening tagline",
    "vars": { "slideNumber": 1, "slideCount": 5, "eyebrow": "Launch", "headline": "One short hook", "subline": "One supporting line" }
  }]
}
```

Work from this page and the templates you copy; `render.mjs` is long, and its refusals name the shot, the slot and the limit. It exports two checks that need no browser: `validateBrand(brand)` and `validateManifest(manifest, { manifestDirectory, templateExists, readTemplateSource })`, where the last two are functions of a template's manifest-relative path. Pass both, since the defaults skip the file and its declared kind. `validateManifest` lists its refusals together, but a malformed brand path, `vars` or `groups` hides others, so rerun it until it passes: first on a manifest you were handed, and last on your own when no browser is available. They check form alone: whether a claim is true, a brand rule is kept, an asset file exists inside the repo, a code range ends inside its file and holds text, a color is valid CSS, `x-article-cover` shows no text or text fits stays yours to check.

Template picker:
- [hook.html](templates/hook.html): a single hook with eyebrow, headline, subline and optional image.
- [carousel.html](templates/carousel.html): a continuous slide set; `slideNumber`/`slideCount` (1-20), eyebrow, headline, subline, optional image, items or code; swipe cue only on slide 1.
- [window.html](templates/window.html): the default for showing a UI change; the real UI window fills the canvas on a brand gradient, with no copy, since the post caption carries it.
- [screenshot.html](templates/screenshot.html): real UI with headline and supporting copy; `deviceFrame: true` only for an inset. A screenshot-kind render whose UI covers under three quarters of the safe area its aspect ratio can fill is refused.
- [stat.html](templates/stat.html): a cited repo figure (`figure`, `label`, `context`); `source` is mandatory.
- [features.html](templates/features.html): headline and `items`, 2-4 short strings.
- [code.html](templates/code.html): real code/terminal excerpt or quickstart command, with headline and supporting copy.
- [release.html](templates/release.html): `version`, `date`, and `highlights` from release notes; prefer `{ "title": "Short title", "detail": "One-line detail" }` objects, with plain strings also accepted.
- [chart.html](templates/chart.html): grouped horizontal bars of cited figures; `series` (1-3 names), `groups` (1-4 `{ "label", "values" }`, one number per series), optional `unit`, `subline` and `note` (a data credit); `source` is mandatory. At most 8 words in `headline`, 10 in `subline`, 8 in `note`, 3 in a series or group label; `eyebrow`, `items`, `highlights`, `code`, `command` are refused.

Placement picker, with safe insets (top right bottom left) and the smallest text in output pixels; templates lay out at half size, so halve them for CSS:
- `instagram-portrait` 1080x1350 (safe 81 65 81 65, text 32) / `instagram-square` 1080x1080 (safe 65 65 65 65, text 32): feed posts and carousel sets.
- `story` 1080x1920 (safe 269 65 672 65, text 32): 9:16 stories with interface overlays reserved.
- `link-card` 1200x630 (safe 0 285 0 285, text 35) / `x-card` 1200x600 (safe 36 72 36 72, text 35): link unfurls; link-card keeps text within the centered square crop.
- `landscape` 1600x900 (safe 54 96 54 96, text 40): X, Bluesky, Threads and LinkedIn in-feed single images.
- `github-social-preview` 1280x640 (safe 64 96 64 96, text 35): repository previews; generous margins protect GitHub and chat crops.
- `youtube-thumbnail` 1280x720 (safe 43 77 120 77, text 35): video thumbnails; the bottom duration-badge band is unsafe.
- `pinterest` 1000x1500 (safe 90 60 90 60, text 29): tall pins.
- `x-article-cover` 3000x1200 (safe 60 150 60 150, text 60): 5:2 X article covers; no copy, since X prints the title, and the renderer refuses any visible text.

List vars other than highlights are arrays of 1-6 nonempty strings rendered as escaped list items into `data-slot-list`. Code uses `"code": { "file": "../../src/example.ts", "startLine": 1, "endLine": 8 }` (inclusive) or a nonempty `command`, exclusively, each at most 12 lines. Commands use explicit newlines with trailing shell backslashes for continuations; tokens stay unwrapped. The renderer fits the longest line down to the placement minimum, then rejects overflow. Excerpts come only from git-tracked files inside the repo. Shorten copy instead of shrinking below the placement minimum. Before a render, judge fit by estimate: a character averages about half the font size, 0.6 in monospace and more in capitals, so leave a line a tenth spare and skip measuring glyphs. A character the font file lacks falls back to a machine font; `fc-query --format '%{charset}\n' <font file>` lists the covered code points in hex; without `fc-query`, compare against the character set the font's publisher states.

Run `node <skill-dir>/scripts/render.mjs --manifest marketing/social/manifest.json --safe-zones --sheet`. Inspect every PNG and `out/review/preview.html`; fix overlap, clipping, low contrast and unused space. Change shot outputs to `out/final/`, then render with `--sheet` without safe zones. Both runs must exit 0. The renderer enforces shapes, assets/fonts, text size and safe insets, PNG dimensions and each placement's byte ceiling (1,000,000, or 5,000,000 for `x-article-cover`); inspect screenshot readability visually. `alt.json` and sibling `sources.json` merge by filename. These files support publication; rendering does not authorize publishing.

## Handoff

Hand over the final PNGs somewhere the carbon unit can open them from a phone, which cannot open a path on this machine. When the host offers an Artifact publishing tool, publish a private page that shows each PNG with its alt text and saves it through `capabilities: {"downloads": true}`, since the viewer blocks plain download links, and give the link. Without that tool, give the `out/final/` paths.

## Clips

A clip shows what a still cannot: an animation, a transition, a state change. Load `capturing-ui` to record it; its motion craft (timing, easing, staging) follows the `animating` skill (`~/.claude/skills/animating`). A demo video of the whole running app goes to `recording-demo-videos`, and a designed social video, or a supplied recording turned into one, to `animating`.

## Scripts

- `scripts/render.mjs`: Validates and renders image manifests; run for safe-zone review and final output.
