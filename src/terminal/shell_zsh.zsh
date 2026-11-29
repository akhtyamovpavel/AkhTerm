# AKHTERM-SHELL-INTEGRATION v1
[[ -n "$AKHTERM_PANE_ID" ]] && [[ -n "$ZSH_VERSION" ]] || return 0
autoload -Uz add-zsh-hook
__akhterm_precmd() {
  local rc=$?
  printf '\033]7;file://%s%s\007' "${HOST:-localhost}" "${PWD// /%20}"
  printf '\033]133;D;%s\007\033]133;A\007' "$rc"
}
__akhterm_preexec() { printf '\033]133;C\007'; }
add-zsh-hook precmd __akhterm_precmd
add-zsh-hook preexec __akhterm_preexec
case "$PS1" in *"133;B"*) ;; *) PS1="${PS1}%{\033]133;B\007%}" ;; esac
