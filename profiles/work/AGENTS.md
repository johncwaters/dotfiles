<pr_status>
A bare "PR status" request means the carbon unit's open PRs in the PostHog org; include another repo only when the carbon unit names it.
</pr_status>

<devbox_tests>
Run PostHog backend tests on the devbox with `~/.dotfiles/profiles/work/devbox/run-tests.sh <pytest arguments>` from the local checkout. A hand-rolled `coder ssh` run shares the test database with other sessions and fails tests that run `git commit`.
</devbox_tests>

<agent_slack_posts>
Send an agent's own Slack message with the team Slack app's `post` command, by the steps in `opening-prs-posthog` Step 7, its print-and-hand-over fallback for a failed `post` included, since the Claude Slack connector signs every message "Sent using Claude". The connector sends only a reply inside a thread, which `post` cannot.
</agent_slack_posts>
