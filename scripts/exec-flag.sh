# shellcheck shell=bash
# Read by setup.sh and user-service.sh: what the installed unit's command names. Reading this file does nothing.

# exec_flag TEXT FLAG: what follows FLAG in TEXT, the installed unit's command line as systemd reads it back, up to the next flag (a
# path may have a space in it).
exec_flag() {
  local t=" ${1#*argv\[\]=}"
  t="${t%% ; *} "
  case $t in *" $2 "*) t=${t#*" $2 "} ;; *) return 1 ;; esac
  t=${t%% --*}
  printf '%s\n' "${t%" "}"
}
