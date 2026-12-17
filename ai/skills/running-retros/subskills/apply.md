# Apply

1. Group picks by target repository. For the dotfiles, work in a fresh worktree off mainline, keeping `~/.dotfiles` itself untouched: `git -C ~/.dotfiles worktree add <scratchpad>/retro-dotfiles -b retro/<date>-<short id> origin/main`. For the session repo, use a worktree the same way unless this session is already in one with a clean tree.
2. Hand that repository's picks to `/specifying` in that worktree as one request, naming each proposal id and asking for each change as its proposal states, smallest form first; a hook comes with its test under `ai/hooks/test/` and its row in `ai/hooks/AGENTS.md`, and deletes the prose its `pairedRetirement` names. Its build reviews and lands every ticket.
3. Mark a proposal `applied` with `set-status` once the ticket implementing it lands. One whose ticket did not land stays `pending` with the reason reported.
4. Undo is `git revert` of that commit; say which commit holds which proposal.
