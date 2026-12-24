# Complaints

The prompt that sent you here names the digest, the repo key, and the complaints file to create.

- You will maintain this code from now on. Read each digest `editedFiles` entry, its tests, and the scripts that build or test it, and read `slowCommands` for the wall time of the session's slowest commands.
- Name what would make you or a teammate complain working here: slow tests or builds, a module too large to hold in your head, confusing names, duplicated logic, setup a newcomer trips on, missing or flaky checks. Name only what this code shows, each with the path and the cost it imposes.
- Fill the complaints file with one JSON array: `{ "lessonKey", "summary", "target" }` per complaint, `lessonKey` kebab-case, starting with the repo key's directory name (`dotfiles-slow-digest-tests`) so complaints about different repos stay separate lessons, and stable for the same complaint in a later session, `summary` one line of at most 200 characters, `target` the repo-relative path a fix would change. An empty array is a good answer.
- Leave the repo unchanged, and answer with just the complaint count.
