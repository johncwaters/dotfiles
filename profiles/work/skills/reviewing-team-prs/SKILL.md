---
name: reviewing-team-prs
description: "Hands one pull request url, posted in the team channel and passed in by the team review watcher, to the reviewing-prs skill so it reviews and posts as usual. Use when a prompt is `/reviewing-team-prs` followed by a pull request url, or when the watcher starts a review."
---
# Reviewing team PRs

When the working folder is not a checkout of the pull request's repository, run `glimmervoid checkout <owner>/<repo>` and work in the folder it prints: the watcher starts in the home folder when no clone exists, and checkout clones it for the next one.

Review the pull request $ARGUMENTS with `/reviewing-prs`, and post the result the way that flow already does.
