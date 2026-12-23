---
name: running-retros
description: "Reviews finished coding sessions for agent-setup friction and proposes at most five enforceable config or code fixes, handing picks to /specifying. Use for /running-retros, \"retro this session\", \"what went wrong this session\", \"review my last sessions\", or an unreviewed-session reminder."
---

# Retro

Turn a session's friction into a change the setup enforces, or into nothing. Review corrections, interrupts, hook and permission denials, repeated failures, review rework, reverts, compactions, and costly subagents. Fixes take the form of a hook, test, skill edit, AGENTS.md line, or retirement. A complainer also names the friction a dev would grumble about in the code the session worked in, such as slow tests, and a recurring complaint becomes a code change.

Most sessions teach nothing durable, and saying so is a good outcome. A lesson earns a change only when it recurs or when the carbon unit corrected the agent outright; everything else waits in the ledger for a second sighting.

## Input

```
/running-retros                           the newest transcript for this checkout
/running-retros <session-id>              one session (a SessionStart reminder names it)
/running-retros --since <YYYY-MM-DD>      every session since that date
```

Write every intermediate file only to the scratchpad directory, keeping repos free of intermediates.

## Step 1: Digest

1. Resolve the session. With no argument, the newest `*.jsonl` directly under `~/.claude/projects/<cwd with every / and . replaced by ->/` is this session. Repo key for the ledger: the parent of `git rev-parse --path-format=absolute --git-common-dir`.
2. Run `digest.ts` into a scratch file. Use only the digest as the transcript view in context. Open a transcript line only to settle an ambiguous incident, by line number, with `sed -n '<line>p' <path> | cut -c1-2000`.
3. Save the carbon unit's PR review comments since the window start (the `--since` date, else the reviewed session transcript's first timestamp) into a second scratch file: `gh search prs --reviewed-by=@me --updated=">=<window start>" --json repository,number`, then for each PR `gh api repos/<owner>/<repo>/pulls/<number>/comments --paginate --jq '.[] | select(.user.login == "<gh login>") | {repo: "<owner>/<repo>", path, body}'`. The owned list (`~/.claude/owned-repos.txt`, else `~/.dotfiles/ai/owned-repos.txt`) decides which comments the judge may turn into checks.
4. Zero incidents, zero `prompts`, zero `specPaths`, zero `editedFiles`, zero `slowCommands`, and zero review comments: record the session as reviewed with an empty run (`report.outcome` `nothing-durable`), which `start-run.ts <digest.json> --nothing-to-review > <run.json>` writes complete for `ledger.ts record-run`, tell the carbon unit there is nothing to review, and stop.

## Step 2: Complain in a fresh context

Spawn one `general-purpose` agent whose prompt carries only the digest file path and this brief, leaving out incidents and conclusions of your own:

- You will maintain this code from now on. Read each digest `editedFiles` entry, its tests, and the scripts that build or test it, and read `slowCommands` for the wall time of the session's slowest commands.
- Name what would make you or a teammate complain working here: slow tests or builds, a module too large to hold in your head, confusing names, duplicated logic, setup a newcomer trips on, missing or flaky checks. Name only what this code shows, each with the path and the cost it imposes.
- Write a JSON array to a scratch path: `{ "lessonKey", "summary", "target" }` per complaint, `lessonKey` kebab-case, starting with the repo key's directory name (`dotfiles-slow-digest-tests`) so complaints about different repos stay separate lessons, and stable for the same complaint in a later session, `summary` one line of at most 200 characters, `target` the repo-relative path a fix would change. An empty array is a good answer.

## Step 3: Judge in a fresh context

Judge the work only in a fresh context outside the session that did it. Spawn one `general-purpose` agent. Its prompt carries only these, as file paths it reads itself: the digest file, the complaints file, the review-comments file, the `ledger.ts show` output file, and the brief [subskills/judge.md](subskills/judge.md), passed by its absolute path under this skill's directory; excluding candidate incidents or conclusions of your own, which anchor the judge. It reads those files plus the config named in the brief, edits nothing, and is done when `validate-report.ts` accepts its run file at a scratch path.

Run `validate-report.ts` on the result; on errors, send the errors back to the same agent once, then stop with the errors if it fails again.

## Step 4: Record

`ledger.ts record-run <run.json>`. This replaces any earlier sightings for these sessions, so each sighting counts once across reruns, and marks the sessions reviewed so the SessionStart reminder drops them.

## Step 5: Pick

Show the proposals from this run plus every pending one from `ledger.ts show`: number, `changeKind`, `target`, summary, and the incidents behind it as `session:line`. List `reported` items separately as things to file elsewhere.

Ask with AskUserQuestion, `multiSelect: true`, one option per proposal, offering at most sixteen per round: this run's first, then the newest pending; a lone proposal is an apply or decline pair. An offered proposal left unpicked is `declined` with `set-status`; say so, since a declined lesson can resurface only through new sightings. A proposal not offered stays `pending` for the next round; say how many.

## Step 6: Apply

With any pick, follow [subskills/apply.md](subskills/apply.md).

## Scripts

Run from `~/.claude/skills/running-retros/` with `node`.

- `digest.ts`: `digest.ts <session-id|transcript.jsonl> [--no-git]` or `digest.ts --since <YYYY-MM-DD> [--no-git]` summarizes transcripts in Step 1.
- `start-run.ts`: `start-run.ts <digest.json> [--nothing-to-review]` prints a run file with its session fields filled. Without the flag its `outcome` is `unjudged`, which no other script accepts until the judge sets it. Pass the flag only after the review-comment fetch succeeded and found none; it refuses a digest with anything to judge.
- `ledger.ts`: `ledger.ts show [--repo <abs path>]`, `record-run <run.json>`, and `set-status <proposal-id> applied|declined` for judging context, recording, and picks.
- `validate-report.ts`: `validate-report.ts <report.json>` validates the judge's run file before recording it.

## Hand off

One line per proposal: id, applied, declined or pending, and the commit. Then the `reported` items, and the lessons recorded as single sightings, so the carbon unit knows what is waiting for a second occurrence.
