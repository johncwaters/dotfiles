# agent-lint invariants

Crashes and unread files stay silent before and after an edit, so a broken program never wedges a session,
and refuse the stamp at a commit, where nothing else would notice (`tests/commit.rs`, `tests/hook.rs`).

What a file alone cannot settle is told after the edit rather than refused before it, since half-finished
code must stay writable (`tests/after_edit.rs`).

`ai/hooks/test/diff-growth.test.mjs` pins these about a commit:

- Both trees are judged in checkouts under HEAD's linter configs, since the live tree would blame a change for
  old problems and a changed config would loosen its own gate.
- Owned code is linted whole, so an untouched caller a change breaks is caught; other repos over the changed
  files alone, to bound the time.
- A repo's `.eslintignore` is deleted from the checkout instead of passing `--no-ignore`, which walks the linked
  ignored folders and ran a session out of memory.
- A crate that does not build or a file a linter cannot read is reported as not judged and leaves both sides of the
  comparison, since partial output reads as clean and problems that vanish that way would pay for new ones.
- Commit checkouts sit in the cache home, since linters walk every parent folder for configs and other accounts can
  write to the shared temp folder.
- Ignored files other than installed packages are left out when Rust changed, since HEAD's build script would write
  through the link into the live checkout.
- Lints are forced, since a repo's flags and attributes could lower plain ones, and each tree builds apart, or
  Cargo replays one tree's warnings for the other.
- Workspace links in `node_modules` are re-pointed at each checkout, or both trees would see the live package.

Ruff, ty, and cargo never run through a mise shim, since a shim reads the repo's mise config and may install a tool
instead of judging (`ai/skills/improving-skills/test/measure.test.ts`, `tests/commit.rs`).

`tools/` holds the limits and rule lists outside every repo, so no repo config loosens them and the skill loop can
tighten them. Its `standard/` twin leaves Rust out, since build scripts would run outside the loop's sandbox.
