# shellcheck shell=bash
# scripts/setup.sh's work in the background (issue 168), read by it: `--apply ID` starts it apart from the shell that asked, so that
# no closed terminal and no agent's time limit ends a build, and comes back at once. `--wait` waits for its end and says how it
# ended. One at a time for a person: two would build into one folder. Reading this file does nothing; setup.sh calls what is in it.

RUN_DIR=$HOME/.cache/theseus/setup # began, pid, log; and at the end `ended`: the exit status and the seconds taken
WAIT="scripts/setup.sh --wait"
WAIT_AT_MOST=540 # seconds, where nobody sits at a terminal: an agent's command is often cut off after ten minutes

minutes() { # minutes SECONDS: in words
  local m=$((($1 + 30) / 60))
  if [ $m = 1 ]; then echo "1 minute"; else echo "$m minutes"; fi
}
run_took() { echo $(($(date +%s) - $(cat "$RUN_DIR/began" 2>/dev/null || date +%s))); }

# Whether one is under way. A number that another process has by now is none.
runs_now() {
  local pid
  pid=$(cat "$RUN_DIR/pid" 2>/dev/null) && [ -n "$pid" ] && tr '\0' ' ' 2>/dev/null <"/proc/$pid/cmdline" | grep -c "setup\.sh" >/dev/null
}

run_start() { # run_start ARGS...: this script again with them, in a session of its own
  mkdir -p "$RUN_DIR" || stop_here 1 "Not started: $RUN_DIR could not be made."
  exec 8>"$RUN_DIR/lock"
  flock 8
  ! runs_now || run_is_on
  rm -f "$RUN_DIR/ended"
  date +%s >"$RUN_DIR/began"
  THESEUS_SETUP_RUNS=1 setsid "$BASH" "$ROOT/scripts/setup.sh" "$@" </dev/null >"$RUN_DIR/log" 2>&1 3>&- 8>&- &
  echo $! >"$RUN_DIR/pid"
  exec 8>&-
}
run_is_on() { stop_here 2 "A setup is under way here, for $(minutes "$(run_took)"), so nothing was started. This waits for its end:" "  $WAIT"; }

# What `run_start` started: the work itself in a process of its own, a line a minute in the log, and how it ended.
run_whole() { # run_whole ARGS...
  local code ticks
  (while sleep 60; do echo "-- $(minutes "$(run_took)") so far"; done) &
  ticks=$!
  THESEUS_SETUP_RUNS=2 "$BASH" "$ROOT/scripts/setup.sh" "$@"
  code=$?
  kill $ticks 2>/dev/null
  echo "-- it ended after $(minutes "$(run_took)"), exit status $code"
  echo "$code $(run_took)" >"$RUN_DIR/ended.new" && mv -f "$RUN_DIR/ended.new" "$RUN_DIR/ended"
  exit $code
}

run_wait() {
  local code took told=0
  [ -e "$RUN_DIR/pid" ] || stop_here 2 "No setup was started here yet. Look first: $AGAIN"
  while runs_now; do
    if [ $told = 0 ]; then
      say "It has worked for $(minutes "$(run_took)"). Its log: $RUN_DIR/log. If this command is cut off, the setup goes on: give it again."
      told=1
    fi
    [ -t 1 ] || [ $SECONDS -lt $WAIT_AT_MOST ] || stop_here 4 "It is not over, after $(minutes "$(run_took)"). Wait on: $WAIT"
    sleep 1
  done
  if ! read -r code took 2>/dev/null <"$RUN_DIR/ended"; then
    tail -n 5 "$RUN_DIR/log"
    stop_here 1 "It was cut off before its end: the machine was started over, or something stopped it. What is done is not done again: $AGAIN"
  fi
  say "It ended at $(date -r "$RUN_DIR/ended" +%H:%M), after $(minutes "$took")."
  case $code in
  # Its last words, which say what there is now and what comes next.
  0 | 3) say; grep -v '^-- ' "$RUN_DIR/log" | awk -v RS= '{ last = $0 } END { print last }' ;;
  *) say "It did not work. The end of its log, $RUN_DIR/log:"; tail -n 25 "$RUN_DIR/log" ;;
  esac
  exit "$code"
}
