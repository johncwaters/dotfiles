---
name: releasing
description: "Cuts a versioned release from the repo's .claude/release-profile.json (derived on first run): preflight gates, changelog freeze, version bump, archetype-specific publish, and evidence-based verification. Use when asked to release, ship, publish, cut a version, or bump and tag."
---

# Release

Profile-driven release runbook. All repo-specific knowledge lives in one tracked file per repo: `.claude/release-profile.json`. Use evidenced facts only: a required field that is absent or contradicts the repo state stops the release.

You apply the Step 1 and Step 2 checks, and each blocks unless it says it warns; `publish.ts` enforces only the push-time checks.

## Step 1: Load or derive the profile

1. Run this from inside the repo, printing its `CLAUDE.md` in the same call when you have not seen it:

   ```
   node "$HOME/.claude/skills/releasing/survey.ts"
   ```

   It fetches, then prints the state every check except the local gates needs. Read further only for a `[cut` part a check depends on; a `[failed` part leaves its check unproven. Act on the outcomes scripts here and in `/landing` print, leaving their source closed.
2. Check the profile. Required: `type` (`flutter_play`, `npm_cli`, `astro_convex_netlify`, `electron_nsis`, or `other`), `versioning` (`scheme`, `version_file`, `tag_format`), `changelog.path`, `git` (`release_from`, `release_commit_pattern`), `gates`, `publish.trigger` (a Step 4 archetype), `rollback.steps`. Open [the schema](references/profile-schema.md) only for an unclear field. Against the repo: version file parses, changelog exists (unless `status: MISSING`), branches, workflow files, and npm scripts it names exist, tag prefix consistent. Any failure = stop, show it, fix profile or repo first.
3. **Present**: also check judgment fields against reality (release-commit pattern against `git log`, trigger archetype against how past releases shipped). Contradiction = stop, show the mismatch, ask whether to fix the profile or the repo.
4. **Absent**: follow [subskills/derive-profile.md](subskills/derive-profile.md), which the survey printed with the schema.
5. The repo's own CLAUDE.md overrides everything (e.g. releases built only in CI).
6. **Live state beats cached notes.** Any profile field describing mutable remote state (a CI/CD variable, a store track, a feature switch) must carry the command that reads it live (convention: a `*_live_check` key). Run it and act on the live value.

## Step 2: Preflight (every release)

Judge every item but 4 from the survey first. When any blocks, report all that do and stop there; fix upstream while keeping every gate enforced.

0. HEAD is not detached, and the tag this release would create does not exist yet.
1. Working tree clean; on a branch the profile allows (integration or release_from; starting from the integration branch is legitimate, so this one warns rather than blocks).
2. Integration and release branches synced with origin (report divergence and keep updates non-forced).
3. CI green on the tip commit when the repo has CI. Red = pull the failure (`gh run view <id> --log-failed`), report it, and **block**.
4. Run the profile's `gates.pre_tag` commands **locally** even when CI is green; its environment can differ.
5. Multi-target repos (`targets` in the profile): list which targets this release touches. Every touched target gets shipped or explicitly deferred with the carbon unit's sign-off.
6. Version sanity: `version_file` value vs latest tag; the new version must be a valid increment with a fresh tag and build number. Pre-1.0, minor means features and patch means fixes; 1.0 is the first public release.
7. Changelog `[Unreleased]` has content. Empty: draft it from conventional commits since the last tag, show for polish, and release only a nonempty section. `status: MISSING`: backfill a Keep-a-Changelog file from existing tags + `git log` before this release ships, then drop the MISSING marker.

## Step 3: Prepare

1. Freeze `[Unreleased]` into `## [X.Y.Z] - YYYY-MM-DD` per the repo's format; generate store notes when the profile defines them (respect caps).
2. Bump `version_file` (and lockfile when the ecosystem pairs them).
3. Stamp the bump without a review: `node "$HOME/.claude/skills/landing/stamp.ts" write --gate releasing --only <version_file> <lockfile> <changelog>`, adding `store_notes.path` when the profile defines it and a newly derived profile on first run; it refuses a tree that changes any other path. Then land the release commit through `/landing` with `--promote`, with the repo's exact `release_commit_pattern` as its subject. This path requires `git.release_from` to equal the survey's `policy.resolved.mainline` and `policy.afterCommit` to be `promote`; when either does not hold, stop and report.

## Step 4: Execute, by archetype

The release request is the approval for every push, tag push, publish, and store promotion: run them without a go-ahead question, and stop only where a gate fails or a step below names its own confirmation. A profile's leftover `approval` key is retired and ignored. `--dry-run` is the preview.

Every branch and tag push in this step goes through the release push script, run from the repo root. After `/landing` promoted the release commit, fetch, create the annotated tag on the promoted `release_from` tip (origin's tip), then run:

```
node "$HOME/.claude/skills/releasing/publish.ts" --tag <tag> [--branch <integration>]
```

Pass `--branch <integration>` when the release fast-forwards the integration branch. Leave `release_from` out of `--branch`: `/landing` already pushed it. Any outcome other than `PUBLISHED` stops the release per the failure posture below.

- `tag_push` (CI releases on tag, e.g. Electron/NSIS or store upload): promote integration to the release branch ff-only before the bump lands; after the tag push above, `gh run watch` the release workflow to completion. **Unsigned-build feed stop:** when a live auto-update feed is enabled (confirmed by a live check) and builds are unsigned, the tag push auto-updates real carbon units to an unsigned build; require explicit carbon-unit confirmation that names exactly that consequence before pushing the tag.
- `workflow_dispatch` (repo owns its release workflow): `gh workflow run <workflow>` with the profile's inputs, monitor the produced PR/run, confirm the downstream tag and release workflow complete. Leave execution of those steps to the workflow.
- `local_script` (e.g. npm publish script): run the repo's script only after commits are in place; afterwards sync the release branch through the release push script so it does not drift behind; confirm registry state and check what landed before re-running a partially failed publish.
- `push_to_main` (host deploys on push, tag is metadata): merge the integration branch into the deploy branch (`release_from`) first when the release content lives there; after the tag push above, watch the host deploy. If the host reports nothing headless (no CI status, no CLI token — Netlify posts nothing to GitHub by default), verify with a **live-site content marker**: a class name or string literal introduced by this release, grepped from the served CSS/JS bundles. After release, sync the integration branch back per the repo's flow, pushing it with the release push script and the release tag.

## Step 5: Verify and report

1. Run every `gates.post_release` command; collect every `gates.evidence` item.
2. "Released" means the evidence bundle is complete: tag exists and points at the release commit, CI run green (when CI), artifact observable where carbon units get it (registry version, store track, live site, update feed).
3. Report: version, evidence list with values, anything skipped and why, and the profile's rollback steps verbatim.

## Failure and rollback posture

On a broken or half-shipped release, follow [subskills/rollback.md](subskills/rollback.md).

## Scripts

- `outcome.ts`: Defines and emits publish outcomes; imported by publish.ts during execution.
- `survey.ts`: Prints the repo state; run once at the start of Step 1.
- `tag-format.ts`: Turns `tag_format` into the pattern both scripts match tags with; imported only.
- `publish.ts`: Validates and atomically pushes release tags and allowed branches; run for every branch or tag push in Step 4.

## Usage

- `/releasing --dry-run` — Steps 1-3 plus a printed execution plan; nothing pushed, tagged, or published
- `/releasing --profile-only` - derive/refresh `.claude/release-profile.json` and stop
