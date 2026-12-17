# Fork

Below `WRITE` permission (`READ`, `TRIAGE`, or no permission), the work needs a fork: ask the carbon unit first, since it creates a new public repo on their account, then run `gh repo fork --remote`. On a fork, the PR targets `parent` and its default branch, and `<mainline>` means the parent's: add it as an `upstream` remote when missing, then `git fetch upstream`. Set `<base>` to `upstream/<mainline>`; the branch must be rebased onto it before its work lands.

In Step 1's PR lookup, use `gh pr list --repo <parent> --head <branch> --state open --json number,url,body,isDraft,state,author`. In Step 6, add `--repo <parent> --base <parent default branch> --head <owner>:<branch>` to `gh pr create`, so the PR opens on the upstream project rather than on the fork.
