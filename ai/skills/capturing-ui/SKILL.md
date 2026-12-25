---
name: capturing-ui
description: "Captures real UI as evidence: before/after screenshot grids in light and dark, hover-and-click GIFs, and frame-exact MP4 clips of real components, with a share page. Use for PR screenshots or recordings, a UI clip for a post, \"screenshot this\", \"record a clip\", or \"show it working\"."
---

# Capturing UI

Capture only real UI: the product's own code, on its own dev server or in a harness that loads its real components. A mockup another session wrote that breaks the brand (a glow, a raw black shadow) gets an override stylesheet injected into the capture page only.

## Working order

Every round trip resends the whole conversation, so batch:

1. **Gather in one message:** the project's notes, code and diff, any existing images, every other skill the task needs, and one `node <skill-dir>/scripts/<script>.mjs --help` per script you will use. That one call prints every command, flag and manifest field, so skip repeating it per command and printing the source beside it; open a script's source only when it fails in a way help does not explain.
2. **Produce and check in one message** where the steps allow. Keep work already done, such as shots or a clip; start at the step that remains, with every review rule below still in force.

`ai/install.sh` installs the scripts' dependencies and links this directory at `~/.claude/skills/capturing-ui`, the path to use in a script for another machine.

## Extensions

Load every `capturing-ui-` extension before capturing; the repo's own screenshot or reviewer guide wins over them. Terms: extension. Defined in `~/.dotfiles/GLOSSARY.md`.

## Screenshots

1. **Own dev server port.** Check `lsof -iTCP:<port> -sTCP:LISTEN` first. Another worktree's server there silently serves the old code, so a before/after grid shows no change.
2. **Before state from mainline, not memory.** Serve it from a second checkout, leaving this one untouched: swapping files in place needs a WIP commit, a stash, or `git restore --worktree`, and each is refused. Run `git worktree add --detach <mktemp -d>/before origin/<mainline>`, install and start the dev server there on its own port (step 1's check applies), and capture the before state from it, the after state from your own server. Then stop that server and `git worktree remove` the directory; a refusal names untracked files the install left, so report them and leave the worktree for the carbon unit.
3. **Capture with `evidence.mjs`.** `grid` for each state with the same selector and area; `gif` for anything that zooms, animates, or reacts. Read the GIF's three frame PNGs, since a GIF cannot be checked by opening the file. Set the theme with `--local-storage` and clear banners with `--dismiss`; an extension names the values for its sites.
4. **Console, both sides.** `grid` prints the console errors it saw; the PR claims "no new errors" only when the before and after sets match.
5. **Exercise beyond looking.** Click the control and check the clipboard, toast, and links. A still proves layout, not behavior. Wait for hydration before clicking: static HTML ignores a click, which reads as a bug.
6. **Preview.** `sheet` writes `preview.html`, GIF and frames under Other files; `open` it and read every image before any leaves the machine.

## Clips

A clip shows an animation, a transition, or a state change. A demo video of the whole live app is the `recording-demo-videos` skill's job. A clip runs the project's real component code and stylesheet on made-up data, excluding mocks, which show something the product does not do, and live sessions, which show the carbon unit's private work.

1. Build a harness directory. Its `index.html` loads the project's real stylesheet and fonts plus one script, which the project's own bundler builds from an entry file importing the real component module and exposing a global function per behavior for each scene's `run`. Framing copy and position overrides go only in the harness page, keeping project code unchanged. Root-absolute font and asset URLs resolve inside the harness directory, so put or link those files there.
2. Write `marketing/social/clip.json` and run `record-clip.mjs` on it. Pick a `cssWidth` close to the component's size: device scale makes up the placement's pixels, so small UI fills the frame sharp. An animation an earlier frame showed running plays on through `pause()` or `animation-play-state: paused`; tell the carbon unit when a scene depends on such a pause.
3. Read every `<out>.scene-<n>.png` the recorder writes, one mid-scene frame each, and rerecord when a scene does not show what the caption says. They are the clip's own frames, so write the alt text from them.
4. Hand it over with `share-page.mjs`, one captions entry per caption plus one for the alt text. Publish that file as an Artifact with `capabilities: {"downloads": true}` and give the carbon unit the link, because a phone cannot open a local path and the Artifact viewer blocks plain download links.

## Scripts

- `scripts/evidence.mjs`: screenshot grids, GIFs, the preview sheet, a PR's before/after table.
- `scripts/record-clip.mjs`: harness scenes to MP4.
- `scripts/share-page.mjs`: a clip and its captions in one page.
