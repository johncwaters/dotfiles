# Layout shift

Run `node ~/.claude/skills/designing-ui/scripts/layout-shift.mjs --url <flow-url> [--steps steps.json]`, with steps as `[{"click": "<selector>"}, {"fill": "<selector>", "value": "..."}, {"scroll": "<selector>"}, {"waitMs": 1500}, {"offline": true}, {"failRequests": "<url glob>", "status": 503}]` walking every state in scope.

`offline` and `failRequests` (a `status` such as 401, 403, 429, or 503, or none for a network error) force the Break it step's failures and last for the rest of the walk; end the walk in a failure state, since the review stamp refuses a report that forced none unless `--no-failure-states <reason>` names why. Rerun until it exits 0: zero shifts, click-driven ones included.

An app that keeps its theme in stored state ignores the emulated color scheme, so pass `--theme-storage <file>` holding `{"light": {<localStorage key>: <value>}, "dark": {...}}`, written before any page script on every load; an app with one theme passes `--one-theme`.

The script loads a URL in Chromium at 640 and 1440 wide in light and dark, scrolls the whole page after load and after the last step, since only on-screen shifts are reported, walks the optional steps, and prints every layout shift as `width mode | when | score | frame url | element rects`, exit 1 while any remain, and exit 3 with no report when a width's light and dark walks end with the same set of computed text and background colors, since that walk measured one theme twice. `--report <file>` outside the checkout also writes a screenshot per width and mode beside it, named after it, and the JSON report the review stamp's `--ui-evidence` takes. Chromium only: Firefox and Safari lack the Layout Instability API.
