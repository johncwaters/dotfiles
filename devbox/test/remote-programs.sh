# shellcheck shell=bash

: "${repoRoot:?source test/harness.sh from a topic test first}"
builtAgentLint="$(bash "$repoRoot/agent-lint/build.sh")"

writeProgram() {
  cat > "$1"
  chmod +x "$1"
}

stubRemotePrograms() {
  local binDirectory="$1"
  cp "$repoRoot/test/fixtures/codex-mcp.cjs" "$binDirectory/codex"
  chmod +x "$binDirectory/codex"
  writeProgram "$binDirectory/claude" <<'STUB'
#!/usr/bin/env bash
printf 'claude %s\n' "$*" >> "$DOTFILES_TEST_LOG"
STUB
  writeProgram "$binDirectory/npm" <<'STUB'
#!/usr/bin/env bash
printf 'npm %s in %s\n' "$*" "$PWD" >> "$DOTFILES_TEST_LOG"
mkdir -p node_modules/.bin
printf '{}\n' > node_modules/.package-lock.json
printf '#!/usr/bin/env bash\nprintf "playwright-core %%s\\n" "$*" >> "$DOTFILES_TEST_LOG"\n' > node_modules/.bin/playwright-core
chmod +x node_modules/.bin/playwright-core
STUB
  writeProgram "$binDirectory/mise" <<'STUB'
#!/usr/bin/env bash
printf 'mise %s\n' "$*" >> "$DOTFILES_TEST_LOG"
STUB
  writeProgram "$binDirectory/dpkg-query" <<'STUB'
#!/usr/bin/env bash
while read -r aptPackageName; do
  printf '%s\tinstall ok installed\n' "$aptPackageName"
done < "$HOME/.dotfiles/profiles/work-server/apt-packages.txt"
STUB
  writeProgram "$binDirectory/cargo" <<STUB
#!/usr/bin/env bash
mkdir -p "\$CARGO_TARGET_DIR/release"
cp -- "$builtAgentLint" "\$CARGO_TARGET_DIR/release/agent-lint"
STUB
}
