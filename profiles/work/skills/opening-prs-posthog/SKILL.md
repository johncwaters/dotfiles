---
name: opening-prs-posthog
description: "Extends /opening-prs on a work machine with PostHog's PR conventions, PostHog visual-evidence uploads, and a closing Slack message for the product area's channel. Use when /opening-prs loads work-machine extensions; invoke /opening-prs instead of this skill."
---

# Open PR: PostHog

PostHog opens pull requests early and often, so reviewers can steer work before it hardens. The core skill reads each repo's conventions; this extension adds visual evidence and a team announcement.

The carbon unit overrides any repo's draft-by-default rule, such as the PR template's "Draft by default", so Step 6 opens a new PR ready for review and marks an existing draft ready unless the carbon unit asks for a draft. Step 7 runs after every Step 6, unasked.

## Step 4: visual evidence

Follow [references/visual-evidence.md](references/visual-evidence.md) together with the core skill's evidence reference.

## Step 7: Slack message

After the PR is posted, draft a short message for its channel and send it as the carbon unit.

A draft gets no unasked message, posted or printed: the announcement waits until the PR is ready for review. A carbon unit asking for a draft's message gets it printed only. When this run opened a new PR ready for review or marked a draft ready, and the channel is known (the search below found it, or it is a team PR), post it unasked through the team-review app's `post` command, which sends with the carbon unit's own Slack user token so the message carries no connector footer: write the message to a scratchpad file, find the carbon unit's PostHog/wizard-docs-agents checkout that has `team-review-watcher` checked out, run `git -C <checkout> pull --ff-only`, then run `node <checkout>/team-review/cli.ts post <file>` for a team PR, which sends to `#wizard-docs-agents`, the channel teammates' team-review watchers read, and otherwise `post <channel-id> <file>` with the channel id the search returned. Exit 0 prints `posted <channel-id> <ts>`; report the channel it went to. Use that command instead of the Slack MCP, whose messages carry a "Sent using Claude" footer.

Otherwise, for a PR ready for review, and whenever no checkout is on `team-review-watcher`, the pull fails, or `post` exits non-zero (an older `cli.ts` without `post` exits 2), print the message in a fenced code block so it copies cleanly, with `post`'s one-line reason above it, and leave sending it to the carbon unit. Update mode on a ready PR prints, unless this run marked the draft ready.

Name the channel, as `#channel-name`, on the line above a printed block. The right channel is the one where PRs for the touched product area already get posted, and that often isn't the carbon unit's own team channel. Find it with the Slack MCP's `slack_search_public`: search the product's name together with `github.com/PostHog`, look at the last two months, and give the carbon unit's own past posts first weight. Name only a channel the search returned. When the search finds none, say so and ask the carbon unit. A team PR needs no search: its channel is `#wizard-docs-agents`. A team PR is one in `PostHog/wizard` or `PostHog/wizard-docs-agents`, a posthog.com docs PR, or a `PostHog/posthog-private` PR touching the knowledge writer.

The team posts PRs as one casual sentence, not a restated PR body, so match that. The agent drafts it, so write it with `/writing-in-voice` on its agent path, Slack side: `:robot-blue:` first, then the team's shape below. A thread reply under it, such as a report of follow-up work, also goes through that agent path's Slack side, without that shape.

- Lead with the bare PR link after the `:robot-blue:` opener, e.g. `https://github.com/org/repo/pull/123`: the composer does not render `<url|label>`, but Slack autolinks and unfurls a bare URL.
- One sentence on what it changes, in the reader's words, not how. That sentence is the whole message: keep evidence, risk, and requests such as "quick stamp?" in the PR body, since posting the link is the ask.
- One workspace emoji where it fits the subject. Find it with the Slack MCP's `slack_search_emojis` (name substring search, e.g. `wizard` finds `:pet_wizard:`) rather than guessing a name, since a custom emoji that does not exist renders as literal text.
- Link every companion PR this run opened or cited in other repos (the backend or config change it depends on), plus the issue it closes and the stack tip or base PR ("review the stack as a whole"), as bare URLs after the sentence.
- Leave out thanks, credits, @-mentions, caveats, and side stories. The PR body holds those.

```
:robot-blue: https://github.com/PostHog/posthog.com/pull/20413 gives the pocket guides setup command the same wizard button :pet_wizard: as the docs install pages instead of the plain grey box.
```

```
:robot-blue: https://github.com/PostHog/wizard/pull/1322 adds `wizard feature-flags`, which creates example backend and frontend flags and wires up their evaluation :bufo-gives-you-a-feature-flag: (gateway allowlist: https://github.com/PostHog/charts/pull/16288)
```

Update mode: the sentence says what changed since the last post, e.g. "retries moved into the task queue, ready for review".
