# shellcheck shell=bash
loadBashCompletionOnce() {
  if [[ -n "${BASH_COMPLETION_VERSINFO:-}" ]] || shopt -oq posix; then
    return 0
  fi
  if [[ -f /usr/share/bash-completion/bash_completion ]]; then
    source /usr/share/bash-completion/bash_completion
  fi
  if isDarwin && [[ -f "$(homebrewPrefix)/etc/profile.d/bash_completion.sh" ]]; then
    # shellcheck source=/dev/null
    source "$(homebrewPrefix)/etc/profile.d/bash_completion.sh"
  fi
}
loadBashCompletionOnce
unset -f loadBashCompletionOnce

_completeProjectNames() {
  local currentWord="${COMP_WORDS[COMP_CWORD]}"
  mapfile -t COMPREPLY < <(compgen -d -- "$PROJECTS/$currentWord")
  COMPREPLY=("${COMPREPLY[@]#"$PROJECTS/"}")
}
complete -o nospace -o filenames -F _completeProjectNames c
