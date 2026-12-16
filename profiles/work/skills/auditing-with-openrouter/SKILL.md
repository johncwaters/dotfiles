---
name: auditing-with-openrouter
description: "Runs an occasional PostHog security audit step on OpenRouter instead of Claude: a blind severity vote from a second model family, or a defensive local proof when Claude's safeguards stopped a proof agent. Use for \"second opinion on this finding's severity\", \"rate this finding blind\", a proof agent that ended with [cyber], a threat-model, poc-build, poc-verify, or chain-search step, or a whole audit pipeline over one folder of PostHog-owned code."
---

# Auditing with OpenRouter

A security finding rated only by Claude has one model family's view, and a Claude proof agent that ends with `[cyber]` leaves the proof unfinished. This skill runs those steps on `deepseek/deepseek-v4.1-flash-1017` through OpenRouter. The job texts and the blind-rating method are adapted from PostHog internal security tooling.

## Rubric

Keep a JSON file outside this repo at `~/.config/openrouter-audit/rubric.json`, or name another with `--rubric-config <file>` or `AUDIT_RUBRIC_CONFIG`: `{"repository": "<owner>/<name>", "ref": "<40-hex commit>", "files": {"rate": [...], "rate-with-proof": [...], "threat-model": [...], "poc-build": [...], "poc-verify": [...], "chain-search": [...]}}`. The tool fetches each listed file with `gh` at that commit on every run and appends it to the step's prompt, so private rubric text stays out of this public repo. Without the setting it runs on this skill's own prompts and says so.

## Key

`audit.ts` reads `OPENROUTER_API_KEY` from the environment, then on macOS from the login Keychain item `openrouter-api-key` (account `$USER`). It refuses to run when neither has the key, and keeps the key in memory only. On macOS `job` takes the key from the Keychain only and refuses while `OPENROUTER_API_KEY` is set, because the sandboxed agent can read the environment of `audit.ts` and its parents. On Linux that environment stays outside the job's container, so run it as `glimmervoid secrets run -- node audit.ts ...` with the key in the vault.

## Pipeline

```
node ~/.claude/skills/auditing-with-openrouter/audit.ts pipeline --target <folder of a PostHog checkout> --audit-dir <new dir> --budget-usd <n> [--parallel 4] [--votes 3]
```

- Runs threat-model, which writes one `findings/T<n>.json` per threat; then, for each finding, up to `--parallel` at once, poc-build, poc-verify when a proof exists, and a blind rating of the verify run; then chain-search. `--audit-dir` must be new or empty.
- `--budget-usd` is one budget for every step together, 2 by default. Parallel calls wait for each other's worst-case reservations instead of failing. A step that exits non-zero or would pass the budget marks its row failed and the rest go on; Ctrl-C marks unfinished rows interrupted and exits 130.
- It ends with a table of id, build verdict, verify result, blind severity with every vote, and spend per finding, then the threat-model and chain-search spend, the path of `chains.md`, and the `spend:` line. Each step's transcript is under `<audit-dir>.runs/`.

## Blind severity vote

```
node ~/.claude/skills/auditing-with-openrouter/audit.ts rate <finding.json|finding.md> [--file <path>[:<start>-<end>]]... [--poc-output <run output>] [--votes 3]
```

- From a JSON finding the tool sends only `title`, `summary`, `description`, `details`, `locations`, `reproduction`, `code`, `cwe`, `component` and `endpoint`, and names every field it kept back, so the vote is blind. A Markdown finding goes out as written, so remove its rating first.
- Pass the code the finding cites with `--file`. With `--poc-output`, the model rates no higher than what that independent run showed. This is the pipeline's severity recheck.
- It asks `--votes` times, 3 by default, and reports the median severity with every vote beside it, since one answer swings between runs. Before the first call it refuses when the budget cannot cover every vote's worst case. The output is `severity`, `impact_class`, `access`, and `evidence`. Report it beside the Claude rating as a separate vote.

## Proof fallback

```
node ~/.claude/skills/auditing-with-openrouter/audit.ts job <threat-model|poc-build|poc-verify|chain-search> --target <PostHog checkout> --audit-dir <dir> [--finding <file>] [--poc-dir <dir>]
```

- Run it when a Claude proof agent stopped with `[cyber]`. It runs OpenCode (the `opencode-ai` npm global on the work profile) on one job with shell and edit tools, writing into `--audit-dir`: `threat-model.md`, `findings/<id>.json`, `pocs/<finding id>/`, `chains.md`. Beside it, a new `<audit-dir>.runs/<time>-<job>-<random>/` per job keeps the prompt, the OpenCode config and session, and the transcript.
- `poc-build` needs `--finding`; `poc-verify` needs `--poc-dir` and refuses `--finding`. `poc-verify` runs on a read-only copy of the proof in its run directory, with the audit directory and the original proof out of the sandbox's reach, so the verifier judges without the finding or the author's notes. It copies `verify-run.txt` and `verify.json` back; a new or changed file outside the copy's `run/` marks the result `inconclusive` and leaves the change in `verify-edits.diff`. Rate the result blind with `rate --poc-output <pocs/<id>/verify-run.txt>`.
- OpenCode talks only to a proxy inside `audit.ts` on 127.0.0.1, which needs a per-run token, forces the routing below, and adds the key. OpenCode's config and environment carry the token only, and its environment keeps only `PATH`, `HOME`, the locale and terminal names and the OpenCode settings, which turn off your `~/.claude` and `~/.agents` skills and `~/.claude/CLAUDE.md`. A call past the budget stops OpenCode.
- On macOS OpenCode runs inside `sandbox-exec`, which allows outbound connections only to the proxy's port and the 4 loopback ports in `$AUDIT_LOOPBACK_PORTS` for a proof's local services, and blocks name lookups, the Keychain and the `.runs` records of other jobs. On Linux it runs in a Docker container from `sandbox/Dockerfile` (built on first use, or named by `AUDIT_SANDBOX_IMAGE`) with no network, a read-only root, no capabilities and your uid; it sees only `--target`, the audit or proof directory, its own run files and `/nix` read-only, reaches the proxy through a mounted socket, and its loopback is its own. Its file tools reach only `--target`, `--audit-dir` and `--poc-dir`; the job refuses any step outside them. Its shell otherwise reads and writes as you, so point `--target` at a PostHog checkout you are ready to run.

## Every run

- Every call sends `provider: {data_collection: "deny", max_price}` and omits OpenRouter's `models` fallback list, so the model stays fixed. `--max-price-prompt` and `--max-price-completion` set the USD-per-1M-token ceiling, 0.3 and 1.2 by default. When `--model` names another model, set its ceiling as well.
- `--budget-usd` caps the run, 0.25 by default for `rate` and 2 for `job` and `pipeline`; `--output-cap` caps each answer, 65536 and 32768 tokens. The tool reserves the worst case for each call, refuses any call that would pass the cap, and always ends by printing a `spend:` line.
- [prompts/safety.md](prompts/safety.md) begins every prompt. Read it before you hand the tool a target. [prompts/rate.md](prompts/rate.md) is the rater's job text; [prompts/jobs/common.md](prompts/jobs/common.md) maps the rubric texts' tools to files, beside [threat-model](prompts/jobs/threat-model.md), [poc-build](prompts/jobs/poc-build.md), [poc-verify](prompts/jobs/poc-verify.md) and [chain-search](prompts/jobs/chain-search.md).

## Scripts

- `audit.ts`: runs one audit step on OpenRouter and prints its result and spend.
