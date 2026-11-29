# AKHTERM-SHELL-INTEGRATION v1
status is-interactive; and set -q AKHTERM_PANE_ID; or exit 0
function __akhterm_osc7 --on-variable PWD
  printf '\e]7;file://%s%s\a' (hostname) (string escape --style=url -- "$PWD" | string replace -a '%2F' '/')
end
function __akhterm_preexec --on-event fish_preexec
  printf '\e]133;C\a'
end
function __akhterm_prompt --on-event fish_prompt
  set -l rc $status
  __akhterm_osc7
  printf '\e]133;D;%s\a\e]133;A\a\e]133;B\a' "$rc"
end
