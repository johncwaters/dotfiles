---
name: composing-social-images
description: "Composes social media images and short UI clips from real repo assets and HTML/CSS, with no AI generation. Use for Instagram posts, stories or carousels, OG images, link cards, X/LinkedIn/Bluesky/Pinterest graphics, launch graphics, GitHub previews, YouTube thumbnails, or a clip of UI behavior."
---

# Social images

Use only real project assets, no stock or generated art. `ai/install.sh` installs dependencies. Output goes in `marketing/social/`.

The first call lists the project's files and prints, by name pattern and at most 8 KB each, README, PRODUCT, changelog, docs matching the request's words and step 1's brand sources; font weights and characters, the [brand.json shape](templates/brand.example.json), the templates the request needs, and any manifest you were handed, with its brand, templates and `--check`. A second, if needed, reads what is missing or cut and views the images you will show. Settle claims, brand rules, line widths and font characters, then one call writes every file and ends in `--check`, or the render given a browser.

1. Inventory `brand-bible/` (color, typography, logo, `shape.yaml`, and each file's misuse list) when present, else DESIGN.md/DESIGN.json frontmatter; then theme tokens, logos and licensed font files. In `brand.json`, the canvas is `background`, card/inset `surface`, heading text `ink`, primary `accent`, text on primary `accentInk`. Dark brands stay dark. Before rendering, fix template copies that break a shape or misuse rule, glows and untinted shadows included. With no brand, fill these roles from the `designing-ui` taste step, or neutral defaults if none resolves, and say which.
2. A system font stack is not a font asset. Fetch the OFL webfont from npm's `@fontsource/<family>` or the foundry's release into `fonts/`, license beside it, and give brand.json the files and their actual weights; code-heavy brands add a monospace `mono`. Branded renders use only those files.
3. Prefer the project's deterministic screenshot tooling on an isolated instance with replayed or fixture data, else representative frames of committed demo media. Record the path used. Capture only real UI, at 2x or cropped less; scale only downward.
4. Copy the chosen templates into `templates/`, keeping each `<html data-template="...">` kind, which validation follows. Asset and code paths are relative to the manifest and stay inside its git top-level, or outside a repo its folder, with no dotfile as code excerpt (skip `git init`). Claims use README/PRODUCT/CHANGELOG wording, only evidenced numbers, testimonials and carbon unit counts. Release version, date and highlights come from CHANGELOG or release notes.
5. Write `manifest.json`. One hook per image; longer copy in the caption. Sets use `carousel.html` throughout; slide 1 is the hook. A CTA that must use `code.html` keeps the set's frame, placement, slide pair, margins and type ramp.

```json
{ "brand": "brand.json", "shots": [{
  "template": "templates/carousel.html", "placement": "instagram-portrait",
  "out": "out/review/launch-1.png", "alt": "Describe it.",
  "source": "README.md, tagline",
  "vars": { "slideNumber": 1, "slideCount": 5, "headline": "Short hook" }
}] }
```

Template copies:
- Restyle by adding only changed declarations last, where they win ties, not by replacing CSS: `sed 's|^</style>|.eyebrow { letter-spacing: 0; }\n&|' <template> > templates/<name>`. Delete declarations that break a brand rule.
- brand.json sets the `--brand-*` variables, else the template default stays. The placement sets the canvas, `--min-text-size` and `--safe-*`.
- Each font role loads one face: `weight` is the file's, or a range if variable; further `files` are fallback formats. Its weight variable is 400, or the nearest declared. Heavier text: body font in `hook` (500, 800), `chart` (700) and `release` highlight titles (700); display font in the `stat` label (700). With one static family, give `display` its bold file and `body` its regular under the same `family`; with two, restyle that text to a weight you have.
- `data-slot` takes its var as text, or as `src` on an `<img>`, removed when absent. `logo` defaults to the brand's; to go without, delete its `<img>`.
- `data-slot-list` gets one escaped `<li>` per string, or `<li><strong>title</strong><span>detail</span></li>` per object; lists other than highlights hold 1-6 nonempty strings.
- Overflowing copy shrinks: the renderer lowers `--canvas-width`, to 60% at the least, so size what you write from it, type as the templates do. Keep copy short, skip height sums; once `--check` passes, leave type and spacing alone until a render shows a fault. Carousel slides stay unscaled.
- Web requests are blocked. The renderer refuses visible text outside the safe insets or below the smallest size, code too wide for its box, a font or image that fails to load, and a raster enlarged past 1.25x in output pixels.

`node <skill-dir>/scripts/render.mjs --manifest marketing/social/manifest.json --check`, needing no browser, checks the form rules, font files, `image`, `logo` and code lines, and once all pass prints each shot's slots and CSS sizes. It replaces your own validation and reading the script, unless a refusal stays unclear. Rerun until it exits 0. Still yours: true claims, brand rules, valid CSS colors, other `<img>`s load, no text on `x-article-cover`, carousel text and code fit.

[Templates](templates/):
- `hook.html`: copy (eyebrow, headline, subline) and optional image.
- `carousel.html`: `hook.html` slots, `slideNumber`/`slideCount` (1-20), `items` or `code`/`command`; swipe cue only on slide 1.
- `window.html`: default for a UI change; real UI on a brand gradient, no copy.
- `screenshot.html`: real UI with copy; `deviceFrame: true` only for an inset. Both refuse UI covering under three quarters of the safe area its aspect ratio can fill.
- `stat.html`: `figure`, `label`, `context`; `source` must cite the repo fact.
- `features.html`: headline and `items`, 2-4 short strings.
- `code.html`: real code/terminal excerpt or quickstart command, with copy; no dots or swipe cue without `slideNumber`/`slideCount`.
- `release.html`: `version`, `date` and 1-6 `highlights`, preferably one-line `{ "title", "detail" }` objects.
- `chart.html`: labelled bars scaled to the largest value; `series` (1-3 names), `groups` (1-4 `{ "label", "values" }`, one number per series), optional `unit`, `subline` and `note` (a data credit); `source` must cite the figures. At most 8 words in `headline`, 10 in `subline`, 8 in `note`, 3 in a series or group label; `eyebrow`, `items`, `highlights`, `code`, `command` are refused.

Placements, safe insets (top right bottom left) and smallest text in output pixels; halve for CSS:
- `instagram-portrait` 1080x1350 (safe 81 65 81 65, text 32) / `instagram-square` 1080x1080 (safe 65 65 65 65, text 32): feeds and carousel sets.
- `story` 1080x1920 (safe 269 65 672 65, text 32).
- `link-card` 1200x630 (safe 0 285 0 285, text 35) / `x-card` 1200x600 (safe 36 72 36 72, text 35): link unfurls; link-card text stays in the centered square crop.
- `landscape` 1600x900 (safe 54 96 54 96, text 40): single images in X, Bluesky, Threads and LinkedIn feeds.
- `github-social-preview` 1280x640 (safe 64 96 64 96, text 35).
- `youtube-thumbnail` 1280x720 (safe 43 77 120 77, text 35): the bottom duration-badge band is unsafe.
- `pinterest` 1000x1500 (safe 90 60 90 60, text 29).
- `x-article-cover` 3000x1200 (safe 60 150 60 150, text 60): any visible text is refused.

Code uses `"code": { "file": "../../src/example.ts", "startLine": 1, "endLine": 8 }` (inclusive) or a nonempty `command`, not both, each at most 12 lines. In a repo, excerpts come only from git-tracked files. Continue a command with a trailing backslash and newline. Code starts at 1.25 times the smallest text and shrinks toward it to fit its longest line, not its height; shorten copy rather than go below. Under a lone one-line headline, `code.html` holds at least 11 lines on square and tall placements, 6 on `landscape`, 5 on `link-card`, 4 on `youtube-thumbnail`, 3 on other wide ones; a subline costs up to two. Estimate line widths: a character averages half the font size, 0.6 in monospace, more in capitals; leave a tenth spare. A character the font lacks falls back to a machine font; `fc-query --format '%{charset}\n' <font file>` lists its hex code points, else see the publisher's set.

Render with `--safe-zones --sheet`, not `--check`: they tint the unsafe margins and write `preview.html` beside the PNGs. Inspect every PNG and the preview, screenshot readability included; fix overlap, clipping, low contrast, empty space. Then set outputs to `out/final/` and use `--sheet` alone. Both must exit 0. A PNG over 1 MB (5 MB for `x-article-cover`) is refused. Rendering does not authorize publishing.

## Handoff

The carbon unit's phone must open the final PNGs. With an Artifact publishing tool, publish and link a private page showing each PNG, saved through `capabilities: {"downloads": true}`, and its alt text; else give the `out/final/` paths.

## Clips

Load `capturing-ui` for an animation, transition or state change; `recording-demo-videos` for the whole running app; `animating` for motion craft, a designed social video or one made from a supplied recording.

## Scripts

- `scripts/render.mjs`: check or render.
