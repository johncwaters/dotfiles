---
name: composing-social-images
description: "Composes social media images and short UI clips from real repo assets and HTML/CSS, with no AI generation. Use for Instagram posts, stories or carousels, OG images, link cards, X/LinkedIn/Bluesky/Pinterest graphics, launch graphics, GitHub previews, YouTube thumbnails, or a clip of UI behavior."
---

# Social images

Use only real project assets, no stock imagery or generated art. `ai/install.sh` installs the dependencies here.

1. Inventory the project's `brand-bible/` (color, typography, logo, `shape.yaml`, and each file's misuse list) when present, else DESIGN.md/DESIGN.json frontmatter; then theme tokens, logos and licensed font files. Map canvas/background to `background`, card/inset to `surface`, heading text to `ink`, primary to `accent`, and text on primary to `accentInk` in `marketing/social/brand.json` ([shape](templates/brand.example.json)). Dark brands stay dark. A template that breaks a shape or misuse rule, a glow or an untinted shadow included, is a defect to fix before rendering. If no brand exists, resolve taste through the `designing-ui` taste step and map it to these roles; use neutral defaults only when none resolves, and tell the carbon unit which.
2. A system font stack is not a font asset. Fetch the OFL webfont from `@fontsource/<family>` on npm or the foundry's release into `marketing/social/fonts/`, its license beside it, and point brand.json at the files and their actual weights. Give code-heavy brands a monospace file in the optional `mono` role. Branded renders use only those files, with machine-font fallback excluded.
3. Prefer the project's deterministic screenshot tooling on an isolated instance with replayed or fixture data, else representative frames from committed demo media. Record the path used. Capture only real UI, at 2x or cropped less; scale images only downward.
4. Copy the selected templates into `marketing/social/templates/`, keeping each `<html data-template="...">` kind even when renamed: validation follows it. Asset and code paths are relative to the manifest and stay inside its git top-level. Outside a repo, skip `git init`: paths stay inside the manifest's folder, and a code excerpt may not be a dotfile. Use README/PRODUCT/CHANGELOG wording for claims; use only evidenced numbers, testimonials and carbon unit counts. Release version, date and highlights come from CHANGELOG or release notes.
5. Write `marketing/social/manifest.json`. One hook belongs on an image; longer copy goes in the caption. Use `carousel.html` throughout a set; slide 1 is the hook. A CTA that must use `code.html` keeps its matching carousel frame, placement, slide pair, margins and type ramp.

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

How `render.mjs` fills a template copy:
- brand.json sets the templates' `--brand-*` variables (`accentInk` is `--brand-accent-ink`); what it omits keeps the template default. The placement sets the canvas, `--min-text-size` and `--safe-*` variables.
- Each font role loads as one face: `weight` is that file's weight, or a range such as `"100 900"` for a variable font, and further `files` are fallback formats, not more weights. The role's weight variable is 400, or the nearest it declares. Some text is heavier: in the body font, `hook.html` (500, 800), `chart.html` (700) and `release.html` highlight titles (700); in the display font, the `stat.html` label (700). With static files, give `display` the bold file and `body` the regular one under the same `family`; CSS picks the face by weight. With two families, set that text in the template copy to a weight you have.
- `data-slot` takes its var as text, or as `src` on an `<img>`, which is removed when the var is absent. `logo` defaults to the brand's; delete that `<img>` to go without.
- `data-slot-list` gets one escaped `<li>` per string, or `<li><strong>title</strong><span>detail</span></li>` per object; lists other than highlights hold 1-6 nonempty strings. `data-slot-code` gets the `code` lines or `command`.
- Chart bars scale to the largest value, each labelled with value, space, unit.
- Web requests are blocked. It then refuses visible text outside the safe insets or below the smallest size, overflowing code, a font or image that fails to load, and a raster enlarged past 1.25x in output pixels, SVG exempt.

Without a browser, `node <skill-dir>/scripts/render.mjs --manifest marketing/social/manifest.json --check` applies the form rules, finds every font file, `image`, `logo` and code line, and writes nothing. Once all pass, it prints each shot's filled, empty and unshown slots and CSS sizes. With this page it replaces your own validation and, unless a refusal stays unclear, opening or searching the scripts. Run it first on a manifest you were handed, last on your own without a browser. One refusal can hide another, so rerun until it exits 0. Still yours to check: claims are true, brand rules kept, colors valid CSS, other `<img>`s load, `x-article-cover` shows no text, text fits.

Template picker, in [templates/](templates/):
- `hook.html`: eyebrow, headline, subline and optional image.
- `carousel.html`: `slideNumber`/`slideCount` (1-20), eyebrow, headline, subline, optional image, `items` or `code`/`command`; swipe cue only on slide 1.
- `window.html`: the default for showing a UI change; real UI on a brand gradient, no copy.
- `screenshot.html`: real UI with headline and supporting copy; `deviceFrame: true` only for an inset. A screenshot-kind render, `window.html` included, is refused when its UI covers under three quarters of the safe area its aspect ratio can fill.
- `stat.html`: `figure`, `label`, `context`; `source` must cite the repo fact.
- `features.html`: headline and `items`, 2-4 short strings.
- `code.html`: real code/terminal excerpt or quickstart command, with headline and supporting copy; no dots or swipe cue without `slideNumber`/`slideCount`.
- `release.html`: `version`, `date` and 1-6 `highlights`; prefer one-line `{ "title", "detail" }` objects over plain strings.
- `chart.html`: grouped horizontal bars; `series` (1-3 names), `groups` (1-4 `{ "label", "values" }`, one number per series), optional `unit`, `subline` and `note` (a data credit); `source` must cite the figures. At most 8 words in `headline`, 10 in `subline`, 8 in `note`, 3 in a series or group label; `eyebrow`, `items`, `highlights`, `code`, `command` are refused.

Placement picker, with safe insets (top right bottom left) and the smallest text in output pixels; templates lay out at half size, so halve them for CSS:
- `instagram-portrait` 1080x1350 (safe 81 65 81 65, text 32) / `instagram-square` 1080x1080 (safe 65 65 65 65, text 32): feed posts and carousel sets.
- `story` 1080x1920 (safe 269 65 672 65, text 32): interface overlays reserved.
- `link-card` 1200x630 (safe 0 285 0 285, text 35) / `x-card` 1200x600 (safe 36 72 36 72, text 35): link unfurls; link-card keeps text within the centered square crop.
- `landscape` 1600x900 (safe 54 96 54 96, text 40): single images in X, Bluesky, Threads and LinkedIn feeds.
- `github-social-preview` 1280x640 (safe 64 96 64 96, text 35).
- `youtube-thumbnail` 1280x720 (safe 43 77 120 77, text 35): the bottom duration-badge band is unsafe.
- `pinterest` 1000x1500 (safe 90 60 90 60, text 29).
- `x-article-cover` 3000x1200 (safe 60 150 60 150, text 60): X prints the title, so any visible text is refused.

Code uses `"code": { "file": "../../src/example.ts", "startLine": 1, "endLine": 8 }` (inclusive) or a nonempty `command`, not both, each at most 12 lines. Continue a command with a trailing shell backslash and a newline; tokens stay unwrapped. An excerpt keeps its indentation. Code starts at 1.25 times the smallest text, line height 1.5, and shrinks to that smallest size to fit its longest line but not its height; shorten copy instead of going below. In a repo, excerpts come only from git-tracked files. Before a render, estimate fit instead of measuring glyphs: a character averages half the font size, 0.6 in monospace, more in capitals; leave a line a tenth spare. A character the font file lacks falls back to a machine font; `fc-query --format '%{charset}\n' <font file>` lists its code points in hex, else check the publisher's stated set.

Render with `--safe-zones --sheet` in place of `--check`. Inspect every PNG and `out/review/preview.html` by eye, screenshot readability included; fix overlap, clipping, low contrast and unused space. Then switch outputs to `out/final/` and render with `--sheet` alone. Both runs must exit 0. A PNG over 1,000,000 bytes (5,000,000 for `x-article-cover`) is refused. `alt.json` and `sources.json` merge by filename. Rendering does not authorize publishing.

## Handoff

Hand over the final PNGs where the carbon unit's phone can open them, not as a local path. With an Artifact publishing tool, publish a private page showing each PNG with its alt text that saves it through `capabilities: {"downloads": true}`, since the viewer blocks plain download links, and give the link. Otherwise give the `out/final/` paths.

## Clips

For an animation, transition or state change, load `capturing-ui` to record it; its motion craft follows the `animating` skill. A demo of the whole running app goes to `recording-demo-videos`; a designed social video, or a supplied recording made into one, to `animating`.

## Scripts

- `scripts/render.mjs`: run this one.
- `scripts/check-manifest.mjs`: the `--check` report.
- `scripts/manifest-rules.mjs`: the form rules.
