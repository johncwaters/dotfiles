---
name: shepherding-prs-posthog
description: "Extends shepherding-prs on a work machine with the wizard-docs team review each merge waits for and the Slack review ask: one :robot-blue: post where a PR's reviewers read. Use when shepherding-prs loads work-machine extensions; invoke shepherding-prs instead of this skill."
---

# Shepherd PRs: PostHog

Each section applies at the `shepherding-prs` step it names, in the action of that skill's pass reference its heading gives. A repo's own rules win over this file.

## Step 3: Slack review ask

Teammates and their review watchers pick a PR up from its Slack channel, so a PR that only waits on GitHub's review request stalls. The pass asks in the channel.

### merge and requestApproval: team review

The carbon unit merges a PR only after a member of `PostHog/team-wizard-docs` other than its author approved the head, so their team sees each change before it lands. An automated approval such as stamphog's sends the pass straight to `merge`, so this runs before `merge` and before the first ask below.

1. List the members with `gh api orgs/PostHog/teams/team-wizard-docs/members --jq '.[].login'`. A member other than the author in `humanApproversOfHead`, or a repo whose own rule merges without review: go on as the pass reference says.
2. Otherwise hold the merge. Add each member who is not the author and not in `requestedReviewers` with `gh pr edit <n> --add-reviewer <login>`, by login, since they asked for people rather than the team alias.
3. Run the first ask below in `#wizard-docs-agents`, Step 7's team-PR channel, whatever product area the PR touches. Then wait as on `waitReview`.

### requestApproval: first ask

Applies once every check on the head has reported and either the team review above holds the PR, or no automated route can approve it: the repo has none, or the route refused or gated for a reason the PR cannot fix.

1. Pick the channel as `opening-prs-posthog` Step 7 does; a hold by the team review uses `#wizard-docs-agents`.
2. Search that channel for the PR's URL with the Slack MCP's `slack_search_public`. A message already carrying the link means the ask was made: send nothing.
3. Otherwise send one message as Sending below says.

### requestApproval: another team's review

Applies when the missing approval belongs to a named team outside the carbon unit's own: a gated verdict naming the team, or a ruleset reviewer the route cannot satisfy. It takes the place of the first ask above, except a team-review hold's ask in `#wizard-docs-agents`, which still goes out. The carbon unit allows a post in that team's channel for this case alone and wants to hear of each one.

1. Find the team's channel with the Slack MCP's `slack_search_channels` on the team's slug, and read its purpose. A purpose that sends review asks elsewhere: send nothing and report that once.
2. Search the channel for the PR's URL. No message: send the first ask as Sending below says. A message already there means the ask was made, by this run or before it: send nothing, since a second post in another team's channel is the carbon unit's call.
3. Report the team and the channel once, in the pass that sent the ask or first found it: a child sends them to the coordinator, which keeps them beside the PR in every checklist so the carbon unit hears of it. Then keep the PR and wait as on any reviewer.
4. No channel that takes review asks, or a send that failed: the hand-back the pass reference gives, naming the team and files, stands.

### answerThreads: re-review ask

In the pass that re-requests a reviewer whose points are all answered, search the channel Step 7 picks for the PR's URL. A message carrying the link that is newer than that reviewer's review means this round's ask was made: send nothing. The search is the record, since a later pass or a restarted run sees the same changes-requested state again. Otherwise this ask is the carbon unit's re-review note from the pass reference, not a `:robot-blue:` post: hand it back with the `#channel` Step 7 picks, and the carbon unit sends it themselves.

### Sending

Draft, lint and send as `opening-prs-posthog` Step 7 says: its message shape through the Slack path of `writing-as-agent`, its `post` command, and its fallback. The session sends unasked, with `post` alone in its Bash call, which the `guard-workflow` hook requires. Where Step 7 prints a message for the carbon unit or asks them for a channel, a child puts the message and its `#channel`, or the fact that none was found, in one message to the coordinator, which lists it under the checklist; the PR stays held. After a send, report the channel once.
