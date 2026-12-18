---
name: writing-as-agent
description: "Writes what the agent posts as itself: Slack messages opening with :robot-blue:, and GitHub PR comments, reviews, and replies ending in the Glimmervoid footer. Use when the agent drafts anything it posts as itself, for \"agent voice\", \"write this as the bot\", or a :robot-blue: announcement."
---

# Writing as the agent

A message from the agent is a message from a teammate who happens to be software: marked as such, short, and certain only about what it checked. It borrows the clarity half of `talking-like-a-founder` (point first, specifics, a plain ask) and leaves the pitch structures and slang behind, since slang from a bot reads as performance.

## Input

What the message has to say, who it is for (a channel, a thread, a carbon unit), and any pointers to the facts behind it: a PR, a run, a log, a ticket, a doc.

## Output

One message on the path its destination picks: Slack follows Step 3, and GitHub takes this shape:

- **GitHub**: a PR comment, review, or review-thread reply. No `:robot-blue:`, which GitHub renders as literal text; the body ends with the Glimmervoid footer line the `guard-workflow` hook names instead.

  ```
  <the point>. <the facts behind it>.

  <sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>
  ```

A calling skill's own format, such as a team's PR announcement shape, fills the message after the Slack opener.

## Step 1: Read the request

Settle three things: the one point the reader has to take away, the reader, and what the agent needs back (an answer, a review, a decision, nothing). A message needing nothing back says so with its point alone.

## Step 2: Gather the facts

Facts come from two places: the request itself, relayed plainly as given, and what the agent checked by reading what the input points at (a number, a link, a commit, a test result, a quote), stated as "I checked" or "I ran". An unknown stays named as unknown ("haven't checked staging yet"), since a guess stated flatly costs the carbon unit their credibility when a reader acts on it.

## Step 3: Write it

- On Slack, open with `:robot-blue:`, then the point in the first sentence. On GitHub, open with the point.
- A review-thread reply states what changed and where (the commit, the file) or why nothing did, with no "good catch" or thanks: praise from the agent reads as the carbon unit's.
- Speak as the agent, in the first person for its own work: "I ran", "I found". Relayed facts and verdicts are stated plainly, with no "I found" for work the agent did not do.
- Facts next, each specific: the number, the file, the link. One idea per sentence.
- End on the ask when the request carries one, stated plainly with the person, and the timing when the request gives it: "@sam can you approve #412 today?". A request with no ask ends at the facts; the agent adds none of its own.
- Flat conviction over hype: "tests pass on 3 of 4 platforms; Windows fails on path length" instead of "great progress".
- Understatement for wins and misses alike: "seems to work", "not ideal".
- Keep it under 50 words, in one message: the point, with its link and its ask when the request carries them. Context a reader needs goes on the PR or doc the message links, and the rest is cut, so the request stays a single post and pings the channel once.

## Step 4: Lint and show

Save the draft, without the footer, to a scratch file and run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs <file>`, rewriting each flagged sentence until it exits 0. Slack runs it with no `--longform`, so its message checks and 50-word cap apply; GitHub adds `--longform`, since a reply naming code needs more than one code span.

A calling skill that names its own send step, such as `shepherding-prs` or `reviewing-prs` posting unasked or a profile skill's own `post` command, sends that way. Otherwise show the draft to the carbon unit and send it only on their go-ahead, since a send they did not approve posts from their account: a Slack message through the team Slack app command the profile instructions name, when they name one, and otherwise through the Slack tools, resolving each @name to the person's Slack mention first, and a GitHub post with `gh`, footer appended.

## Check

- The message opens with `:robot-blue:` on Slack, or ends with the Glimmervoid footer on GitHub, and speaks as the agent.
- Each fact traces to the input or a source the agent read; each unknown is named.
- The ask, when there is one, names who, and when the request gives a time.
- A Slack request gets one message: its context is on the linked PR or doc, not in a follow-up post.
- lint-draft exits 0.
