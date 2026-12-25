---
name: composing-social-images
description: "Composes social media images and short UI clips from real repo assets and HTML/CSS, with no AI generation. Use for Instagram posts, stories or carousels, OG images, link cards, X/LinkedIn/Bluesky/Pinterest graphics, launch graphics, GitHub previews, YouTube thumbnails, or a clip of UI behavior."
---

# Social images

Use only real project assets, no stock imagery or generated art. `ai/install.sh` installs the dependencies. All output goes in `marketing/social/`.

The first call lists the project's files and also prints, by name pattern and at most 8 KB each, README, PRODUCT, changelog, docs matching the request's words and step 1's brand sources; font weights and characters, the [brand.json shape](templates/brand.example.json), the templates the request needs, and any manifest you were handed, with its brand, templates and `--check`. One second call, if needed, reads what is still missing or was cut and views the images you will show. Settle claims, brand rules, line widths and font characters, then one call writes every file and ends in `--check`, or the render if you have a browser.

1. Inventory `brand-bible/` (color, typography, logo, `shape.yaml`, and each file's misuse list) when present, else DESIGN.md/DESIGN.json frontmatter; then theme tokens, logos and licensed font files. In `brand.json`, canvas/background is `background`, card/inset `surface`, heading text `ink`, primary `accent`, text on primary `accentInk`. Dark brands stay dark. Before rendering, fix a template copy that breaks a shape or misuse rule, a glow or untinted shadow included. With no brand, fill these roles from the `designing-ui` taste step, or neutral defaults only when none resolves, and say which.
2. A system font stack is not a font asset. Fetch the OFL webfont from npm's `@fontsource/<family>` or the foundry's release into `fonts/`, license beside it, and give brand.json the files and their actual weights; code-heavy brands add a monospace `mono`. Branded renders use only those files.
3. Prefer the project's deterministic screenshot tooling on an isolated instance with replayed or fixture data, else representative frames from committed demo media. Record the path used. Capture only real UI, at 2x or cropped less; scale only downward.
4. Copy the chosen templates into `templates/`, keeping each `<html data-template="...">` kind, which validation follows, even when renamed. Asset and code paths are relative to the manifest and stay inside its git top-level; outside a repo, inside its folder, with no dotfile as code excerpt (skip `git init`). Claims use README/PRODUCT/CHANGELOG wording and only evidenced numbers, testimonials and carbon unit counts. Release version, date and highlights come from CHANGELOG or release notes.
5. Write `manifest.json`. One hook per image; longer copy goes in the caption. Use `carousel.html` throughout a set; slide 1 is the hook. A CTA that must use `code.html` keeps its matching carousel frame, placement, slide pair, margins and type ramp.

```json
{ "brand": "brand.json", "shots": [{
  "template": "templates/carousel.html", "placement": "instagram-portrait",
  "out": "out/review/launch-1.png", "alt": "Describe the image.",
  "source": "README.md, tagline",
  "vars": { "slideNumber": 1, "slideCount": 5, "headline": "One short hook" }
}] }
```

How `render.mjs` fills a template copy:
- brand.json sets the `--brand-*` variables; what it omits keeps the template default. The placement sets the canvas, `--min-text-size` and `--safe-*`.
- Each font role loads as one face: `weight` is that file's weight, or a range such as `"100 900"` for a variable font, and further `files` are fallback formats. A role's weight variable is 400, or the nearest declared. Heavier text: in the body font, `hook` (500, 800), `chart` (700) and `release` highlight titles (700); in the display font, the `stat` label (700). For one family in static files, give `display` the bold file and `body` the regular under the same `family`; for two families, set that text in the template copy to a weight you have.
- `data-slot` takes its var as text, or as `src` on an `<img>`, removed when absent. `logo` defaults to the brand's; delete its `<img>` to go without.
- `data-slot-list` gets one escaped `<li>` per string, or `<li><strong>title</strong><span>detail</span></li>` per object; lists other than highlights hold 1-6 nonempty strings.
- Copy that overflows its box shrinks with its gaps and padding, to 60% at the least, stopping at the smallest text. Keep copy short and skip height sums; once `--check` passes, leave type and spacing alone until a render shows a fault. Carousel slides stay unscaled.
- Web requests are blocked. It refuses visible text outside the safe insets or below the smallest size, code too wide for its box, a font or image that fails to load, and a raster enlarged past 1.25x in output pixels.

`node <skill-dir>/scripts/render.mjs --manifest marketing/social/manifest.json --check` needs no browser and writes nothing. It checks the form rules, font files, `image`, `logo` and code lines, and once all pass prints each shot's filled, empty and unshown slots and CSS sizes. It replaces your own validation and, unless a refusal stays unclear, reading the scripts. One refusal can hide another, so rerun until it exits 0. Still yours to check: true claims, brand rules, valid CSS colors, other `<img>`s load, `x-article-cover` shows no text, carousel text and code fit.

Templates, in [templates/](templates/):
- `hook.html`: copy (eyebrow, headline, subline) and optional image.
- `carousel.html`: the `hook.html` slots, `slideNumber`/`slideCount` (1-20), `items` or `code`/`command`; swipe cue only on slide 1.
- `window.html`: default for a UI change; real UI on a brand gradient, no copy.
- `screenshot.html`: real UI with copy; `deviceFrame: true` only for an inset. In both, UI covering under three quarters of the safe area its aspect ratio can fill is refused.
- `stat.html`: `figure`, `label`, `context`; `source` must cite the repo fact.
- `features.html`: headline and `items`, 2-4 short strings.
- `code.html`: real code/terminal excerpt or quickstart command, with copy; no dots or swipe cue without `slideNumber`/`slideCount`.
- `release.html`: `version`, `date` and 1-6 `highlights`, preferably one-line `{ "title", "detail" }` objects.
- `chart.html`: bars scaled to the largest value, labelled value, space, unit; `series` (1-3 names), `groups` (1-4 `{ "label", "values" }`, one number per series), optional `unit`, `subline` and `note` (a data credit); `source` must cite the figures. At most 8 words in `headline`, 10 in `subline`, 8 in `note`, 3 in a series or group label; `eyebrow`, `items`, `highlights`, `code`, `command` are refused.

Placement picker, with safe insets (top right bottom left) and smallest text in output pixels; halve for CSS:
- `instagram-portrait` 1080x1350 (safe 81 65 81 65, text 32) / `instagram-square` 1080x1080 (safe 65 65 65 65, text 32): feed posts and carousel sets.
- `story` 1080x1920 (safe 269 65 672 65, text 32).
- `link-card` 1200x630 (safe 0 285 0 285, text 35) / `x-card` 1200x600 (safe 36 72 36 72, text 35): link unfurls; link-card text stays in the centered square crop.
- `landscape` 1600x900 (safe 54 96 54 96, text 40): single images in X, Bluesky, Threads and LinkedIn feeds.
- `github-social-preview` 1280x640 (safe 64 96 64 96, text 35).
- `youtube-thumbnail` 1280x720 (safe 43 77 120 77, text 35): the bottom duration-badge band is unsafe.
- `pinterest` 1000x1500 (safe 90 60 90 60, text 29).
- `x-article-cover` 3000x1200 (safe 60 150 60 150, text 60): X prints the title, so any visible text is refused.

Code uses `"code": { "file": "../../src/example.ts", "startLine": 1, "endLine": 8 }` (inclusive) or a nonempty `command`, not both, each at most 12 lines. Excerpts keep their indentation and, in a repo, come only from git-tracked files. Continue a command with a trailing shell backslash and newline; tokens stay unwrapped. Code starts at 1.25 times the smallest text and shrinks toward it to fit its longest line, not its height; shorten copy instead of going below. Under a lone one-line headline, `code.html` holds at least 11 lines on square and tall placements, 6 on `landscape`, 5 on `link-card`, 4 on `youtube-thumbnail`, 3 on other wide ones; a subline costs up to two. Estimate line widths instead of measuring glyphs: a character averages half the font size, 0.6 in monospace, more in capitals; leave a tenth spare. A character the font lacks falls back to a machine font; `fc-query --format '%{charset}\n' <font file>` lists its code points in hex, else see the publisher's stated set.

Render with `--safe-zones --sheet` in place of `--check`. Inspect every PNG and `out/review/preview.html` by eye, screenshot readability included; fix overlap, clipping, low contrast, unused space. Then set outputs to `out/final/` and render with `--sheet` alone. Both runs must exit 0. A PNG over 1 MB (5 MB for `x-article-cover`) is refused. `alt.json` and `sources.json` merge by filename. Rendering does not authorize publishing.

## Handoff

The carbon unit's phone must open the final PNGs. With an Artifact publishing tool, publish and link a private page showing each PNG, saved through `capabilities: {"downloads": true}`, and its alt text; otherwise give the `out/final/` paths.

## Clips

Load `capturing-ui` to record an animation, transition or state change (motion craft: `animating`); `recording-demo-videos` for the whole running app; `animating` for a designed social video or a supplied recording made into one.

## Scripts

- `scripts/render.mjs`: run this one.
- `scripts/check-manifest.mjs`: `--check` report.
- `scripts/fit-copy.mjs`: shrinks copy.
- `scripts/manifest-rules.mjs`: the form rules.
