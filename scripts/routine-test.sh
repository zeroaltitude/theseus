#!/usr/bin/env bash
# The same test environment as the judging gate. Forward nextest arguments and status.
gate="$(dirname "$0")/gate.sh"
# In a command's private user namespace root is nobody, so the tests that want root's own files can never pass there: they are left
# out, and it is said. They run wherever root is root: in a command of the owner's work, in work.land, in the gate.
if [ "$(stat -c %u /)" != 0 ]; then
  echo "routine-test: root is nobody in this command's namespace: the sudo tests are left out, and run where root is root" >&2
  conf=$(mktemp) && trap 'rm -f "$conf"' EXIT
  left='test(/^sudo::|^tests_sudo::|mains_sudo_tests_pass_in_a_self_run/)'
  printf '[profile.default]\ndefault-filter = "not %s"\n' "$left" > "$conf"
  bash "$gate" --routine-test --tool-config-file "theseus:$conf" "$@"
  exit
fi
exec bash "$gate" --routine-test "$@"
