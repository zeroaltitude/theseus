#!/usr/bin/env bash
# The suite with a clock some days ahead, so that a date in a test is found before its day comes: on 2027-01-01 two tests that held
# the year 2026 made main red. CI runs it weekly (.github/workflows/clock.yml). A date test that fails here fails on main that day.
#   scripts/clock-ahead.sh DAYS [nextest arguments]
# It needs libfaketime (Ubuntu: apt-get install faketime). Only the wall clock moves: waits and timeouts are as ever. The build
# runs on today's clock.
set -euo pipefail
days=${1:?how many days ahead}; shift
lib=$(ls /usr/lib/*/faketime/libfaketimeMT.so.1 2>/dev/null | head -1)
[ -n "$lib" ] || { echo "clock-ahead: no libfaketime here (apt-get install faketime)" >&2; exit 2; }
here=$(dirname "$0")
"$here/routine-test.sh" "$@" --no-run
run=$(mktemp); trap 'rm -f "$run"' EXIT
# Each test program starts under the library; cargo, nextest and the build do not.
printf '#!/bin/sh\nLD_PRELOAD=%s FAKETIME=+%sd DONT_FAKE_MONOTONIC=1 NO_FAKE_STAT=1 exec "$@"\n' "$lib" "$days" > "$run"
chmod +x "$run"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="$run"
echo "clock-ahead: the tests think it is $(date -u -d "+$days days" +%F)"
"$here/routine-test.sh" "$@"
