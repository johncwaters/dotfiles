---
name: capturing-ui
description: "Captures real UI as evidence: before/after screenshot grids in light and dark, hover-and-click GIFs, and frame-exact MP4 clips of real components, with a share page. Use for PR screenshots or recordings, a UI clip for a post, \"screenshot this\", \"record a clip\", or \"show it working\"."
---

# Capturing UI

Capture only real UI: the product's own code, on its own dev server or in a harness that loads its real components. A mockup another session wrote that breaks the brand (a glow, a raw black shadow) gets an override stylesheet injected into the capture page only.

## Working order

Every extra round trip resends the whole conversation, so batch:

1. **Gather in one message:** the project's notes, code and diff, any existing images, every other skill the task needs, and `node <skill-dir>/scripts/<script>.mjs --help` for each script you will use. Help is the full interface; open a script's source only when it fails in a way help does not explain.
2. **Produce and check in one message** where the steps allow. Work already done, such as shots taken or a clip recorded, is not redone; start at the step that remains, with every review rule below still in force.

`ai/install.sh` installs the scripts' dependencies in this directory and links it at `~/.claude/skills/capturing-ui`, the path to use in a script for another machine.

## Extensions

Load every `capturing-ui-` extension before capturing; the repo's own screenshot or reviewer guide wins over them. Terms: extension. Defined in `~/.dotfiles/GLOSSARY.md`.

## Screenshots

1. **Own dev server port.** Check `lsof -iTCP:<port> -sTCP:LISTEN` first. Another worktree's server on the same port answers `localhost` and silently serves the old code, so a before/after grid shows no change.
2. **Before state from mainline, not memory.** Serve it from a second checkout and leave this one untouched: swapping files in place needs a WIP commit, a stash, or `git restore --worktree`, which the commit guard, the stash deny rule, and Safety Net each refuse. Run `git worktree add --detach <mktemp -d>/before origin/<mainline>`, install and start the dev server there on its own port (step 1's check applies), and capture the before state from it while your own server serves the after state. Then stop that server and `git worktree remove` the directory; a refusal names untracked files the install left, so report them and leave the worktree for the carbon unit.
3. **Capture with `evidence.mjs`.** `grid` for each state with the same selector and area; `gif` for anything that zooms, animates, or reacts. Read the GIF's three frame PNGs, since a GIF cannot be checked by opening the file. Set the theme with `--local-storage` and clear banners with `--dismiss`; an extension's reference names the values for its sites.
4. **Console, both sides.** `grid` prints the console errors it saw; the PR claims "no new errors" only when the before and after sets match.
5. **Exercise beyond looking.** Click the control and read the clipboard, check the toast, check links. A still proves layout, not behavior. Wait for hydration before clicking; a click on static HTML does nothing and reads as a bug.
6. **Preview.** `sheet --dir <dir>` writes `preview.html`, with the GIF and frames under Other files; `open` it and read every image before any leaves the machine.

## Clips

A clip shows what a still cannot: an animation, a transition, a state change. A demo video of the whole live app is the `recording-demo-videos` skill's job instead. A clip runs the project's real component code and stylesheet on made-up data, excluding mocks and live sessions, because a mock shows something the product does not do and a live session shows the carbon unit's private work.

1. Build a harness directory. Its `index.html` loads the project's real stylesheet and fonts plus one script, bundled with the project's own bundler from an entry file that imports the real component module and exposes a global function per behavior (`window.playScene = (sceneIndex, message) => celebrateMerge(message, scenes[sceneIndex])`). Framing copy and position overrides go only in the harness page, keeping project code unchanged. Root-absolute font and asset URLs resolve inside the harness directory, so put or link those files there.
2. Write `marketing/social/clip.json` and run `record-clip.mjs --manifest` on it.

```json
{
  "harness": "harness/merge-celebrations",
  "placement": "instagram-square",
  "cssWidth": 480,
  "out": "out/final/merge-celebrations.mp4",
  "scenes": [{ "run": "playScene(0, 'Merged Acme/app#1322')", "durationMs": 4800 }]
}
```

   `cssWidth` is the viewport the component lays out in and the placement's pixels come from device scale, so pick one close to the component's size and small UI fills the frame sharp. Recording seeks each running animation to the frame being shot, so `pause()` or `animation-play-state: paused` on one an earlier frame showed running is ignored and it plays on. Tell the carbon unit when a scene depends on such a pause.
3. Read every `<out>.scene-<n>.png` the recorder writes beside the clip, one mid-scene frame each, and rerecord when a scene does not show what the caption says.
4. Hand it over with `share-page.mjs`, one captions entry per caption plus one for the alt text. Publish that file as an Artifact with `capabilities: {"downloads": true}` and give the carbon unit the link, because a local path cannot be opened from a phone and the Artifact viewer blocks plain download links.

## Scripts

- `scripts/evidence.mjs`: screenshot grids, GIFs, the preview sheet, and the before/after table for a PR.
- `scripts/record-clip.mjs`: records harness scenes from `clip.json`.
- `scripts/share-page.mjs`: puts a clip and its captions in one page for a phone.
