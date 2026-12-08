<pr_status>
A bare "PR status" request means the carbon unit's open PRs in the PostHog org; include another repo only when the carbon unit names it.
</pr_status>

<devbox_tests>
Run PostHog backend tests on the devbox with `~/.dotfiles/profiles/work/devbox/run-tests.sh <pytest arguments>` from the local checkout. A hand-rolled `coder ssh` run shares the test database with other sessions and fails tests that run `git commit`.
</devbox_tests>
