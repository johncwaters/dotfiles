---
name: running-retros
description: "Reviews finished coding sessions for agent-setup friction and proposes at most five enforceable config or code fixes, handing picks to /specifying. Use for /running-retros, \"retro this session\", \"what went wrong this session\", \"review my last sessions\", or an unreviewed-session reminder."
---

# Retro

Turn a session's friction into a change the setup enforces, or into nothing: most sessions teach nothing durable, and saying so is a good outcome. A lesson earns a change only when it recurs or when the carbon unit corrected the agent outright; everything else waits in the ledger for a second sighting.

## Input

```
/running-retros                           the newest transcript for this checkout
/running-retros <session-id>              one session (a SessionStart reminder names it)
/running-retros --since <YYYY-MM-DD>      every session since that date
```

Write intermediate files only to the scratchpad directory. Steps 1 and 4 are one call each: fill in absolute paths and run them first, without listing folders or reading scripts.

## Step 1: Digest

```bash
cd ~/.claude/skills/running-retros; scratch=<scratchpad>/retro; digestFile="$scratch/digest.json"
mkdir -p "$scratch"
node digest.ts <session> > "$digestFile"; echo "digest: $?"
wc -c "$digestFile"; head -c 12000 "$digestFile"
repoKey=$(dirname "$(git -C <session checkout> rev-parse --path-format=absolute --git-common-dir)")
ghRepo=$(cd <session checkout> && gh repo view --json nameWithOwner --jq .nameWithOwner); echo "gh repo: $? $ghRepo"
windowStart=$(node -p 'const digest = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); digest.startedAt ?? ""' "$digestFile")
node ledger.ts show --repo "$repoKey" > "$scratch/ledger.json"; echo "ledger: $?"
gh api user --jq .login || printf 'no login\n'
: > "$scratch/prs.json"; [ -n "$windowStart" ] && [ -n "$ghRepo" ] && <the search in item 3, into "$scratch/prs.json">; echo "search: $?"; cat "$scratch/prs.json"
```

Any status but 0 is a failure to fix, and its empty output proves nothing. A digest over 12000 bytes is shown cut; the rest is in the file.

1. `<session>` is the session id. With no argument, it is this session: in agy, this conversation's id; in Claude Code, the newest `*.jsonl` directly under `~/.claude/projects/<cwd with every / and . replaced by ->/`; in Codex, the newest top-level `rollout-*.jsonl` under `~/.codex/sessions/` whose `session_meta.payload.cwd` matches `<cwd>`; in pi, the newest `*.jsonl` under `~/.pi/agent/sessions/` whose first line's `cwd` matches `<cwd>`. For a date it is `--since <YYYY-MM-DD>`, and `windowStart` is that date.
2. Use only the digest as the transcript view in context. Open a transcript line only to settle an ambiguous incident, by line number, with `sed -n '<line>p' <path> | cut -c1-2000`.
3. Save the carbon unit's PR review comments on the session checkout's repository since the window start (the `--since` date, else the reviewed session transcript's first timestamp) into a second scratch file: `gh search prs --repo "$ghRepo" --reviewed-by=@me --updated=">=<window start>" --json repository,number`, then for each PR `gh api repos/<owner>/<repo>/pulls/<number>/comments --paginate --jq '.[] | select(.user.login == "<gh login>") | {repo: "<owner>/<repo>", path, body}'`. Comments on other repositories stay out, since a retro offers only fixes from the repository it runs in. The owned list (`~/.claude/owned-repos.txt`, else `~/.dotfiles/ai/owned-repos.txt`) decides which comments the judge may turn into checks.
4. Zero incidents, zero `prompts`, zero `specPaths`, zero `editedFiles`, zero `slowCommands`, and zero review comments: record the session as reviewed with an empty run (`report.outcome` `nothing-durable`): `node start-run.ts <digest.json> --nothing-to-review > <run file> && node ledger.ts record-run <run file>`, only after the comment search and every fetch succeeded. Its one-line reply is the whole check. Tell the carbon unit there is nothing to review, and stop. Leave the transcript and the repo unread.

## Step 2: Complain in a fresh context

Spawn one `general-purpose` agent. Its prompt carries only absolute paths, with `Scope:`, `Out of scope:`, and `Definition of done:` on separate lines: the brief [subskills/complain.md](subskills/complain.md) to follow, the digest file, the repo key, and the complaints file to create in the scratchpad. Leave the brief unread here, and add no incidents or conclusions of your own.

## Step 3: Judge in a fresh context

Only a context outside the session that did the work may judge it. Spawn one `general-purpose` agent. Its prompt carries only absolute paths, with `Scope:`, `Out of scope:`, and `Definition of done:` on separate lines: the brief [subskills/judge.md](subskills/judge.md) to follow, the digest, complaints, review-comments and `ledger.ts show` output files, and the scratch path for its run file. Leave the brief unread here, and add no candidate incidents or conclusions, which anchor the judge. It edits nothing else and is done when `validate-report.ts` accepts its run file.

Step 4 validates again; send any errors back to the same agent once, and if it fails again stop with them.

## Step 4: Record

```bash
cd ~/.claude/skills/running-retros; runFile=<run.json>; shown=<scratchpad>/ledger-after.json
wc -c "$runFile"; head -c 12000 "$runFile"; echo
node validate-report.ts "$runFile" && node ledger.ts record-run "$runFile" && node ledger.ts show --repo <repo key> > "$shown"; echo "record: $?"
wc -c "$shown"; head -c 15000 "$shown"
```

This prints all that Step 5 shows; when `wc` counts more bytes than were printed, read the rest from that file. Recording replaces these sessions' earlier sightings and marks them reviewed.

## Step 5: Pick

Show the proposals from this run plus every pending one from `ledger.ts show`: number, `changeKind`, `target`, summary, and the incidents behind it as `session:line`. This run's are in the run file; `show` gives each pending proposal `incidents`, the lines its lesson has now in its `sessionIds`; a rerun can move or drop them, so name every one of those sessions without a line and say the ledger holds none for it. List `reported` items separately as things to file elsewhere.

Ask with AskUserQuestion, `multiSelect: true`, one option per proposal, offering at most sixteen per round: this run's first, then the newest pending; a lone proposal is an apply or decline pair. An offered proposal left unpicked is `declined` with `set-status`; say so, since a declined lesson can resurface only through new sightings. A proposal not offered stays `pending` for the next round; say how many.

## Step 6: Apply

With any pick, follow [subskills/apply.md](subskills/apply.md).

## Scripts

Run from `~/.claude/skills/running-retros/` with `node`, passing absolute paths.

- `digest.ts`: summarizes Claude Code, Codex, agy, and pi transcripts; also takes a transcript path, `--agy-dir`, `--codex-dir`, `--pi-dir`, and `--no-git`.
- `start-run.ts`: prints a run file with its session fields filled, for the judge or an empty run.
- `ledger.ts`: `show`, `record-run`, and `set-status <proposal-id> applied|declined`.
- `validate-report.ts`: checks a run file.

## Hand off

One line per proposal: id, applied, declined or pending, and the commit. Then the `reported` items, and the lessons recorded as single sightings.
