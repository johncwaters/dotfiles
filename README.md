# dotfiles

How I set up my Linux workstation, my home server, my work Mac, and my work devbox: shell, git,
editor, fonts, services, and a big Claude Code and Codex setup. One command, `dot`, brings a
machine in line with this repo, and a nightly timer runs it again so no machine drifts.

It's public so you can read it and take pieces, but running it as is installs my profiles, my
repos, and my agent rules. Fork it and write your own profile first.

## What's worth borrowing

- **`ai/`, the agent setup.** Shared rules live in [`ai/AGENTS.md`](ai/AGENTS.md), and 23 skills in
  `ai/skills/` cover the loop I work in: [`specifying`](ai/skills/specifying/SKILL.md) plans a change
  before any edit, [`reviewing-code`](ai/skills/reviewing-code/SKILL.md) runs a multi-lane review
  through [`ai/workflows/qa-swarm.js`](ai/workflows/qa-swarm.js), and
  [`landing`](ai/skills/landing/SKILL.md) commits only a tree that review stamped. The hooks in
  `ai/hooks/` and the [`agent-lint`](agent-lint) program enforce the rules instead of asking nicely,
  so an `else`, a `useEffect`, or an edit before a spec gets denied at the tool call.
- **The converge model.** [`AGENTS.md`](AGENTS.md) holds the invariants: symlink instead of copy,
  installers safe to rerun, retired tools listed so machines that have them drop them, and work a run
  still owes recorded as state under `$XDG_STATE_HOME/dotfiles`.
- **The test harness.** [`test/harness.sh`](test/harness.sh) runs every installer in a sandboxed home
  with stubbed commands, so the Linux and macOS paths both get tested on one machine without
  touching the real one.

## Set up a machine

The `personal`, `server`, and `work-server` profiles are Linux only, and `work` is macOS only.
Bootstrap refuses a mismatch, because a converge on the wrong OS would half apply before failing.

Clone the repository through `gh`, which follows its configured Git protocol, including SSH at
work, then run `dot` from the clone, which finds it in place and skips its own clone. Both blocks
below are for a fresh machine, since the clone step aborts on a path that already exists; a machine
that has already converged reruns plain `dot`.

```sh
sudo apt-get update
sudo apt-get install -y gh git
gh auth login
gh repo clone johncwaters/dotfiles ~/Projects/dotfiles
~/Projects/dotfiles/bin/dot --profile server
```

### Fresh mac

Run as the account that will own the machine; the profile is `work`. Apple ships bash 3.2,
so `bootstrap` re-execs through Homebrew bash before any topic runs. `--profile work`
is the only profile that converges there.

```sh
xcode-select --install
sudo -v
/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
eval "$(/opt/homebrew/bin/brew shellenv 2>/dev/null || /usr/local/bin/brew shellenv)"
brew install gh
gh auth login
gh repo clone johncwaters/dotfiles ~/Projects/dotfiles
~/Projects/dotfiles/bin/dot --profile work
```

Homebrew comes first by hand because `gh` has to exist before the repository
is cloned, and `bootstrap` then finds it already installed. A Mac that already has
Homebrew and an authenticated `gh` (`gh auth status`) starts at `gh repo clone`. Choose
SSH when `gh auth login` asks for the Git protocol on the work Mac.

`sudo -v` asks the account password once and the Homebrew installer runs on that
credential; if it has lapsed by the time the shell topic appends `/etc/shells`, that
step asks again; `chsh` asks the account password itself. So a carbon unit sits at the
keyboard for the first run.

The first line opens Apple's installer dialog and returns at once; wait for it to finish
before the rest, since Homebrew needs the Command Line Tools. An unattended run warns
instead of asking and a later hand `dot` finishes it. Then open a new terminal, which
is now Homebrew bash, and run `dot status`. Converging again is plain `dot`.

Entry points: [converge and status](bin/dot), [bootstrap](script/bootstrap),
[collect](script/collect), [test suite](test/run-all.sh).
The [repository invariants and map](AGENTS.md) cover checkout safety and link ownership;
[script/lib/render.sh](script/lib/render.sh) owns rendered destinations.

## Profiles

Profile inputs live beside `profiles/<name>/profile.json`: `packages.txt`, `apt-packages.txt`, `repos.txt`, `mise.toml`, `AGENTS.md`,
`skills/`, `hooks/`, `lib/`, `ai.json`, `codex-hooks.json`, `agy-hooks.json`, `review-checklist.md`, `mcp-servers.json`,
`settings.overlay.json`, `npm-globals-remove.txt`, `coder.json`, `devbox/`, `vscodium-mcp.json`,
`glimmervoid.overlay.json`, `vscodium.json`.

- `personal`: this workstation
- `server`: headless, no editor or desktop topics
- `work`: Claude and Codex only, no other model CLIs; work integrations originate here.
- `work-server`: Linux devbox; `ai.json` extends work agent additions without inheriting laptop topics, and `apt-packages.txt` lists the work toolchain.
- `cloud`: Glimmervoid Cloud tenant VM; shell, agent-lint, ai and git only, since the tenant image owns glimmervoid and every boot reruns `bin/dot`, so no converge timer.

AI inheritance uses `extends` in `ai.json`;
`ai/test.sh` pins inherited additions, file fallback, confinement, profile isolation,
foreign-entry preservation, quiet reruns, and no-profile preservation; `test/repo-wiring.sh`
pins the shared boundary. Shared mise tools apply everywhere; a profile `mise.toml` contains only additions.

## Topics

| Topic | Installs |
| --- | --- |
| `shell` | `~/.bashrc` and `~/.bash_profile` stubs; `~/.localrc` first, then the profile's topics' `*.bash`; a `c` completion over `$PROJECTS` |
| `git` | global gitconfig, with identity and credentials in `~/.gitconfig.local` |
| `ai` | Claude Code and Codex: agents, hooks, hud, shared skills, workflows; profile skills in `profiles/<name>/skills/` |
| `agent-lint` | the program that refuses an agent's edit when it breaks a coding rule, built from source on each machine |
| `vscodium` | settings, keybindings, mcp.json, extensions |
| `glimmervoid` | dashboard config, plus the user service on profiles that serve Glimmervoid |
| `converge` | a nightly user timer running `dot`, the one converge outside Glimmervoid's cgroup that can pay a restart a hosted run left owed |
| `fonts` | CommitMono |
| `dictation` | ydotoold user service |
| `screenshot` | flameshot desktop entry and save path |
| `terminal` | Ghostty, its config, and COSMIC's default terminal |
| `mise` | Node and CLI tools through mise, with shims on PATH so each project gets the version it pins |
| `packages` | system packages, python tools, and their removals, retired npm globals included |
| `repos` | clones the working set |
| `tailscale` | the tailnet client |
| `coder` | the Coder CLI |
| `devbox` | glimmervoid on the Coder devbox, which converges its own `~/Projects/dotfiles` clone through `dot --profile work-server` |
| `peripherals` | Logitech tooling and the headset udev rule; Logi Options+ on macOS |
| `desktop` | macOS login and relaunch with no reopened apps or restored windows |

Vendored third-party skills are listed in [NOTICE.md](NOTICE.md).

## Machine-local files

Anything holding a path, hostname, or credential is untracked, with a tracked
example documenting its shape: `repos/repos.example.txt` for `repos/repos.txt`,
`glimmervoid/config.example.json` for `glimmervoid/config.json`, `git/gitconfig.local.example`
for `~/.gitconfig.local`, and `shell/localrc.example` for `~/.localrc`.
`~/.claude/settings.json` is rendered from `ai/settings.base.json` plus the active
profile's `settings.overlay.json`. `.machine-profile` is written by `script/bootstrap`.

`profiles/work/vscodium-mcp.json` reads its PostHog token from the environment, so
`POSTHOG_PERSONAL_API_KEY` has to be exported where VSCodium can see it.

`johnwaters.glimmervoid-visions` is built on this machine and published to no marketplace, so
`vscodium/extensions.txt` cannot name it. Install it by hand with
`codium --install-extension <path>.vsix`; exact sync keeps it, because an extension whose
manifest says `private` is never pruned.

## License

MIT, in [LICENSE](LICENSE). The vendored skill, the CommitMono font, and two Glimmervoid sound
clips keep their own terms, listed in [NOTICE.md](NOTICE.md).
