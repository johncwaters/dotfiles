---
name: planning-quarters
description: "Fills the carbon unit's part of their team's quarterly planning Google Doc (reflections, HOGS, goals, anti-goals, roadmap) from their real quarter of work, in the team's style and their voice, tied to PostHog's business missions, with every number checked. Drafts locally and writes to the live doc only on a go-ahead, as suggestions by default. Use for \"quarterly planning\", \"fill out my planning doc\", \"HOGS\", \"Q1 goals\", \"reflections\", or a link to a planning doc or its Slack thread."
---

# Quarterly planning

The team reads every row before the planning discussion, so a row earns its space with sourced facts, a take worth arguing about, and a clear tie to what the company is trying to do this quarter.

Read each section's subskill as you reach it, and only for the sections asked for; with none named, do them in the doc's order:

- [reflections](subskills/reflections.md): last quarter against its goals.
- [hogs](subskills/hogs.md): Hopes, Obstructions, Growth, Sneak attack.
- [goals](subskills/goals.md): goals, anti-goals, and the roadmap.

## Step 1: Find the doc

- Use the doc or Slack thread link the carbon unit gave. With neither, search Drive for the coming quarter's planning doc (`title contains 'Q<n> <year> Planning'`). Several hits: prefer the one naming the carbon unit's team that they last modified, and confirm it with them.
- Read the thread for due dates and the facilitator's notes on what each section wants. With no thread given, search Slack for the doc's link.
- Read the doc once with the Google Docs connector. A large doc lands in a JSON file the tool result names: parse it with a script, walk each tab's tables, and find the carbon unit's row by the first cell, noting the `tabId` of the tab that holds it. Say which of their cells already hold text, since those get a replace, reframe, or add proposal rather than a fresh draft. Record the sponsor note (business missions, momentum and leverage) and every other carbon unit's name on the team.
- Read the doc id, team, and missions fresh each run: they change each quarter.

## Step 2: Gather the quarter

- **Work:** `gh search prs --owner PostHog --author @me --created ">=<quarter start>" --limit 200 --json repository,number,title,state,url`, the same with `--merged-at`, and issues opened in the window.
- **Context:** Slack, public channels first, for launches, decisions, and feedback the carbon unit got. Note the channel of any claim from a private channel or DM.
- **Numbers:** query the PostHog MCP for every usage or outcome figure the draft might cite. A capped list is not a count.
- **Last quarter:** the carbon unit's goals row in the previous quarter's planning doc, which reflections grade.
- Ask the carbon unit only for what these sources cannot show.

## Step 3: Study the team

Read the last two or three quarters' planning docs for this team. Per section, note how each teammate writes: length, bluntness, how far past their own projects they reach. Draft to that range, not to the carbon unit's past habit when it differs.

## Step 4: Draft

- Draft in `~/Documents/planning/<quarter>-<login>.md`, one heading per doc section, and open it with Glimmervoid `session edit`. Put it on a board only when the carbon unit asks.
- Load `writing-in-voice` and write on its published path. Run `node ~/.claude/skills/writing-in-voice/scripts/lint-draft.mjs --longform <draft>` until it exits 0.
- Name the business mission each goal and hope serves, and whether it is momentum or leverage. Flag any item that maps to none, with a hook that would tie it in.

## Step 5: Verify every claim

Re-check the finished draft one claim at a time against its primary source: `gh pr view` for each PR's state, a fresh query for each number, the doc for anything quoted from it. A Slack message is a lead, not proof. Fix or drop each claim that fails and list the corrections when showing the draft.

## Step 6: Show, then write

- Show the draft with its corrections and private-source notes. The carbon unit's edits to the draft file are fixed facts: keep their wording as written.
- Write to the live doc only on the carbon unit's go-ahead, and only to their own row. Default to suggestions: `update_doc` with `writeControl: { requiredRevisionId, writeMode: "SUGGEST" }`. Edit directly only when the carbon unit says to.
- Put that `tabId` in every request's `location` and `range`: without it every request goes to the first tab. Indices are UTF-16. Re-read the doc right before writing, find each anchor by its text, and apply inserts and deletes in descending index order. A revision mismatch means the doc moved: re-read, re-find, retry.
- Re-read the row after writing and show what landed.
