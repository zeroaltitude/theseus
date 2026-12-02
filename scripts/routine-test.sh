#!/usr/bin/env bash
# The same test environment as the judging gate. Forward nextest arguments and status.
exec bash "$(dirname "$0")/gate.sh" --routine-test "$@"
