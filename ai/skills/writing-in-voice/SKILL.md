---
name: writing-in-voice
description: "Writes anything someone else reads: as the carbon unit (Slack, email, GitHub issues and PRs, docs, posts), as the agent (:robot-blue: Slack, footered GitHub comments), or a team design doc. Use for writing, replying, rewriting, or tightening one, \"in my voice\", and before posting any draft."
---

# Writing in voice

Everything written on the carbon unit's behalf for someone else to read goes through this skill: one voice, one list of tells, one lint, and a path picked by who reads it. Chat replies to the carbon unit are not drafts.

## Core principle

The carbon unit writes like a senior engineer in casual-professional mode: warm but efficient, technically precise while staying relaxed. Think "the teammate everyone likes getting messages from." Both paths respect a smart, busy reader; the message path keeps the human quirks, and the published path trades them for structure.

## Pick the path

- **Message**: a turn in a conversation, read now by the carbon units in it (Slack, email, texts, chats, a customer reply). Follow [subskills/message.md](subskills/message.md).
- **Published**: posted where others read it later. Follow [subskills/published.md](subskills/published.md), which picks its template: `subskills/blog-or-post.md`, `subskills/docs-or-tutorial.md`, or `subskills/launch-or-pitch.md`.
- **Agent**: anything the agent posts as itself, a GitHub comment, review, or thread reply carrying the Glimmervoid footer, or a Slack message opening with `:robot-blue:`, the PR announcement from `/opening-prs` included. Follow [subskills/agent.md](subskills/agent.md).
- **Design doc**: a team design doc, MVP spec, RFC, proposal, or project status doc, planned through drafting, review, and shipping. Follow [subskills/design-doc.md](subskills/design-doc.md), which walks `subskills/design-doc/sources.md`, `subskills/design-doc/draft.md`, `subskills/design-doc/evidence.md`, `subskills/design-doc/review.md` with `templates/review-brief.md`, `subskills/design-doc/ship.md`, and `subskills/design-doc/mvp-spec.md`; its sentences follow the published path.
- A calling skill that names a path wins over this list, even when its text lands on GitHub or a ticket.
- Load every `writing-in-voice-` extension before drafting, on any path; each names the paths and steps it applies to. Terms: extension. Defined in `~/.dotfiles/GLOSSARY.md`.

## Shared rules

- **A supplied draft's facts are fixed.** Rewriting a draft the carbon unit wrote? Their facts, nouns, and claims stay. Reorder and cut, but add no detail they did not write, and ask when a sentence needs one.
- **Lead with the new part.** Sharing something (a demo, a doc, a PR)? Settle first whether the audience already saw it. If they did, skip the intro and recap of what it is.
- **Name the code, not the person.** Writing up a bug's cause, name the code and why it exists rather than who added it ("came in with #19560", "added by @x"): naming them reads as blame and pings them.

## Tells that mark prose as machine-written

Readers can tell, and these are not how the carbon unit writes. Strip every one on sight, on every path. `scripts/lint-draft.mjs` flags filler words, machine vocabulary, corporate openers and sign-offs, em dashes, kicker clauses, teasers, engagement bait ("like if you agree", "follow for more"), a message over 50 words or with 2 or more code spans, and, with `--longform`, emoji bullets; these it does not:

- **Reflexive triplets**, "It's not X, it's Y" more than once per piece, stacked rhetorical questions, uniform sentence length, and emoji bullets in a message.
- **Endings that recap**, or a name signed under the message.
- **An aphorism standing in for the fact** ("A switch you've flipped zero times is a switch you hope works"). State the fact or the instruction.
- **A balanced contrast pair the reader must decode** ("A flag decides whether someone gets a feature, and a payload decides how"). Say what the thing is.
- **A dramatized cost** ("A rollback is a revert, a build, and a deploy, and your users see the bug for as long as all three take"). Name the concrete steps plainly.
- **A setup line narrating the story's progress** ("It's a pretty average conversation, nothing out of the norm"). Start at the event.

Docs reviewers call the last four "Claudish" and send the page back.

## Scripts

- `scripts/lint-draft.mjs`: run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs <draft-file>` (or pipe the draft on stdin) on every draft before showing or sending it, adding `--longform` on the published path and `--channel x` for a post bound for X, which counts each link as X does and fails over 280, and rewrite or delete each flagged sentence as its output says until it exits 0.
