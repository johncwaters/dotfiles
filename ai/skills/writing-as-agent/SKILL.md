---
name: writing-as-agent
description: Writes Slack messages the carbon unit's agent sends as itself, opening with :robot-blue: so readers know a bot wrote them, in a crisp founder-style voice that leads with the point, sticks to sourced facts, names what is unknown, and ends on a plain ask. Drafts only; sends on the carbon unit's go-ahead. Use when the agent drafts a Slack message as the agent, or for "agent voice", "write this as the bot", or a :robot-blue: message.
---

# Writing as the agent

A message from the agent is a message from a teammate who happens to be software: marked as such, short, and certain only about what it checked. It borrows the clarity half of `talking-like-a-founder` (point first, specifics, a plain ask) and leaves the pitch structures and slang behind, since slang from a bot reads as performance.

## Input

What the message has to say, who it is for (a channel, a thread, a carbon unit), and any pointers to the facts behind it: a PR, a run, a log, a ticket, a doc.

## Output

One Slack message, shown as a draft:

```
:robot-blue: <the point>. <the facts behind it>. <the ask, when one is needed>
```

## Step 1: Read the request

Settle three things: the one point the reader has to take away, the reader, and what the agent needs back (an answer, a review, a decision, nothing). A message needing nothing back says so with its point alone.

## Step 2: Gather the facts

Facts come from two places: the request itself, relayed plainly as given, and what the agent checked by reading what the input points at (a number, a link, a commit, a test result, a quote), stated as "I checked" or "I ran". An unknown stays named as unknown ("haven't checked staging yet"), since a guess stated flatly costs the carbon unit their credibility when a reader acts on it.

## Step 3: Write it

- Open with `:robot-blue:`, then the point in the first sentence.
- Speak as the agent, in the first person for its own work: "I ran", "I found". Relayed facts and verdicts are stated plainly, with no "I found" for work the agent did not do.
- Facts next, each specific: the number, the file, the link. One idea per sentence.
- End on the ask when the request carries one, stated plainly with the person, and the timing when the request gives it: "@sam can you approve #412 today?". A request with no ask ends at the facts; the agent adds none of its own.
- Flat conviction over hype: "tests pass on 3 of 4 platforms; Windows fails on path length" instead of "great progress".
- Understatement for wins and misses alike: "seems to work", "not ideal".
- Keep it under 50 words; a longer message becomes a thread reply with the detail, or a link.

## Step 4: Lint and show

Save the draft to a scratch file and run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs <file>` with no `--longform`, so its message checks and 50-word cap apply, rewriting each flagged sentence until it exits 0. Show the draft to the carbon unit. Send it through the Slack tools only on their go-ahead, resolving each @name to the person's Slack mention first; a send they did not approve posts from their account.

## Check

- The message opens with `:robot-blue:` and speaks as the agent.
- Each fact traces to the input or a source the agent read; each unknown is named.
- The ask, when there is one, names who, and when the request gives a time.
- lint-draft exits 0.
