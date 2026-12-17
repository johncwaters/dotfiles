# Draft to ready

Draft under a repo rule that names when to mark it ready (such as CI passing), new or in update mode: carry it to ready in this run, since a draft requests no reviewers. Run `gh pr checks <number> --watch --fail-fast` in the background; a fresh PR can report no checks for its first minute, so rerun it after a minute when it says so. On exit 0, run `gh pr ready <number>`. Otherwise keep it a draft and report each failing check from `gh pr checks <number> --json name,bucket,link`. A draft the carbon unit asked for stays a draft.
