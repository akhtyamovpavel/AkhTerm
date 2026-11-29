# AKHTERM-SHELL-INTEGRATION v1
[ -n "$AKHTERM_PANE_ID" ] && [ -n "$BASH_VERSION" ] || return 0
__akhterm_osc7() {
  local p="$PWD" out="" i c
  for ((i = 0; i < ${#p}; i++)); do
    c="${p:i:1}"
    case "$c" in [a-zA-Z0-9._~/-]) out+="$c" ;; *) printf -v c '%%%02X' "'$c"; out+="$c" ;; esac
  done
  printf '\033]7;file://%s%s\007' "${HOSTNAME:-localhost}" "$out"
}
__akhterm_preexec() {
  [ -z "${__akhterm_in_prompt:-}" ] && return 0
  __akhterm_in_prompt=
  printf '\033]133;C\007'
}
__akhterm_precmd() {
  local rc=$?
  __akhterm_osc7
  printf '\033]133;D;%s\007\033]133;A\007' "$rc"
  __akhterm_in_prompt=1
}
case ";${PROMPT_COMMAND:-};" in
  *";__akhterm_precmd;"*) ;;
  ";;") PROMPT_COMMAND="__akhterm_precmd" ;;
  *) PROMPT_COMMAND="__akhterm_precmd;${PROMPT_COMMAND}" ;;
esac
case "$PS1" in *"133;B"*) ;; *) PS1="${PS1}\[\033]133;B\007\]" ;; esac
trap '__akhterm_preexec' DEBUG
