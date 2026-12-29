---
name: writing-as-agent
description: "Writes what the agent posts as itself: Slack messages opening with :robot-blue:, and GitHub PR comments, reviews, and replies ending in the Glimmervoid footer. Use when the agent drafts anything it posts as itself, for \"agent voice\", \"write this as the bot\", or a :robot-blue: announcement."
---

# Writing as the agent

Write as a teammate who happens to be software: short, no slang or pitch.

## Step 1: Gather the facts

Read everything the request points at in one command, with no listing first: `tail -n 200 <folder>/*` prints each file in a folder under its name. Read the rest of a file that fills the 200 lines before relying on it. Relay what the request says plainly, as given. Say "I checked" or "I ran" only for what the agent did itself. Name an unknown as unknown ("haven't checked staging yet"): a guess stated flatly costs the carbon unit their credibility when a reader acts on it.

## Step 2: Write it

- **Slack path**: open with `:robot-blue:`, then the point. One message under 50 words with at most one code span. Context goes on the PR or doc it links. A calling skill's own format, such as a team's PR announcement shape, fills the message after the opener.
- **GitHub path** (a PR comment, review, or thread reply): open with the point, with no `:robot-blue:`. End with the Glimmervoid footer. A thread reply is a turn in a conversation with a teammate: open with what the outcome means for them in plain words (what can no longer happen, or why nothing changed), then point at the one test or file that shows it, and put the mechanism in a collapsed `<details>` block. `guard-workflow` refuses a footered reply or PR comment over 60 words outside that block, code, URLs, and the footer. No thanks, "good catch", or "you were right", since praise or agreement from the agent reads as the carbon unit's; `guard-workflow` refuses a footered reply that opens with one.
- Point at a change by its file, test, or PR link; the lint rejects a commit hash on both paths.
- Then the facts, each specific (the number, the file, the link), one idea per sentence, in the first person for the agent's own work.
- End on the ask when the request carries one, with the person, and the time when given: "@sam can you approve #412 today?". With no ask, end at the facts and add none.
- Flat over hype: "the import works, but it is slow on large files", not "great progress".

## Step 3: Save and lint

Write the draft and lint it in one command, rewriting each flagged sentence until it exits 0.

- Slack: `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs <file>`
- GitHub, with the draft in a scratch file; this writes the body only once the lint passes:

  ```
  node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs --longform <draft> && { cat <draft>; printf '\n%s\n' '<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>'; } > <body>
  ```

## Step 4: Show, then send

A calling skill that names its own send step, such as `shepherding-prs` or `reviewing-prs` posting unasked or a profile skill's own `post` command, sends that way. Otherwise show the draft and send it only on the carbon unit's go-ahead, since a send they did not approve posts from their account. Send approved wording as it is.

- Slack: through the team Slack app command the profile instructions name, when they name one, and otherwise through the Slack tools, resolving each @name to the person's Slack mention first.
- GitHub: with `gh`, footer included.
