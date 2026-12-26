#!/usr/bin/env bash
# What .github/workflows/ci.yml runs on GitHub's own machines (issue 180): the commit gate (scripts/gate.sh) in pieces, since
# one machine of four cores would take hours for it whole. Every command is the gate's own; what a stock runner cannot
# do is named in left-out.txt beside this file, with why, and said in each run.
#
#   ci.sh short          the gate's checks that compile nothing
#   ci.sh build OUT      the test build, the checks that need it, and OUT: a tar of all that the parts run
#   ci.sh part I N OUT   part I of N of the suite, from that tar
#   ci.sh locked         the lock file holds what the manifests ask for
#   ci.sh planted        the fix taken out of the tree (planted.py): do its tests fail? Leaves the tree changed
#   ci.sh room           what a stock runner lets a test do, and has space for
#   ci.sh nextest        the test runner, by its digest
#
# No secret is in any of it, and none is asked for.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_INCREMENTAL=0
# A stock runner has 16 GB of memory and 14 of disk. The test build with lines for a debugger wants more, and so do three compilers
# at once now and then (measured: the machine ends it); with two and no lines it fits, in 20 minutes on four quick cores.
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=2
here=scripts/ci

say() { printf '\n== %s\n' "$*"; }

# Everything the gate runs before it compiles, and that needs nobody's machine.
short() {
  say shape; scripts/shape.sh
  say "context ceiling"; python3 scripts/context-ceiling.py --quiet
  say "status page"; python3 scripts/status-page.py
  say features; scripts/features.sh
  say "the guard's own tests"; python3 -m unittest -q scripts/test_keel_guard.py
  say "the gate's own tests"; python3 -m unittest -q scripts/test_gate_tree.py
  say "these scripts' own tests"; python3 -m unittest -q scripts/tests/test_ci.py
}

# The lock file names every package that the manifests ask for. Cargo would write a lock that does not, here and on every machine
# that builds main after it, with whatever version is the newest that day.
locked() {
  cargo metadata --locked --format-version 1 >/dev/null
}

# The tests that are left out, as nextest's filter: every line of left-out.txt that is no comment.
left_out() {
  sed -E 's/[[:space:]]*#.*$//; /^[[:space:]]*$/d' "$here/left-out.txt" |
    awk '{ printf "%s(binary_id(=%s) & test(=%s))", (NR > 1 ? " | " : ""), $1, $2 }'
}

build() {
  say "the lock"; locked
  say "the test build"
  cargo nextest run --workspace --no-run
  say "the protocol's types"
  scripts/gate.sh --routine-test --workspace --no-fail-fast \
    -E 'package(theseus-protocol) & test(=ts::the_cockpits_types_are_generated_from_the_rust_ones)'
  git diff --exit-code -- cockpit/src/protocol.gen
  say "the recall tests"; scripts/recall-tests.sh
  say "a turn's frames"
  target/debug/theseus-sim bench turn --check --runs 5 --burst 0
  say "the parts' tar"
  # The archive holds the test programs and what they run. The web page's build is read by the tests of `/`.
  cargo nextest archive --workspace --archive-file "$1.nextest" --archive-format tar-zst
  tar -cf "$1" -C "$(dirname "$1")" "$(basename "$1").nextest" -C "$PWD" crates/theseusd/cockpit/dist
  rm -f "$1.nextest"
  ls -l "$1"
}

# In a unit of the user's own that may make groups of its own, as the project's machines run it: a job's limits are a group's.
# It is given this machine's PATH, what is set here, and nothing else of the runner's environment.
unit() {
  XDG_RUNTIME_DIR="/run/user/$(id -u)" systemd-run --user --quiet --wait --collect --pipe -p Delegate=yes \
    --working-directory="$PWD" --setenv=PATH="$PATH" --setenv=CARGO_INCREMENTAL=0 --setenv=CARGO_TERM_COLOR=never \
    --setenv=CARGO_PROFILE_DEV_DEBUG=0 --setenv=CARGO_BUILD_JOBS=2 --setenv=PLANTED_LEFT_OUT="$(left_out)" "$@"
}

part() {
  local i=$1 n=$2 tar=$3 skip
  tar -xf "$tar" crates/theseusd/cockpit/dist
  tar -xOf "$tar" "$(basename "$tar").nextest" | tar --zstd -xf - -C .
  rm -f "$tar"
  # Cargo makes this one for the tests of a program, and an archive does not hold it.
  mkdir -p target/tmp
  skip="$(left_out)"
  say "part $i of $n; left out on this machine, by name:"
  grep -vE '^[[:space:]]*(#|$)' "$here/left-out.txt" || echo "nothing"
  unit scripts/gate.sh --routine-test --no-fail-fast \
    --binaries-metadata target/nextest/binaries-metadata.json --cargo-metadata target/nextest/cargo-metadata.json \
    --target-dir-remap "$PWD/target" --workspace-remap "$PWD" \
    --partition "hash:$i/$n" ${skip:+-E "not ($skip)"}
}

# A stock runner forbids a user what L1 is made of (user namespaces), and starts no user manager of ours. Both are asked for
# here, on a machine that is thrown away after the job.
room() {
  sudo sysctl -qw kernel.apparmor_restrict_unprivileged_userns=0 || true
  sudo loginctl enable-linger "$(id -un)" || true
  # Its manager comes up a moment later.
  for _ in $(seq 60); do [ -S "/run/user/$(id -u)/bus" ] && break; sleep 1; done
  # Programs of others that this project never runs: about 30 GB, which a debug build needs.
  sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /usr/local/.ghcup /opt/hostedtoolcache/CodeQL || true
  # And room for a moment in which two compilers want more memory than there is.
  if sudo fallocate -l 8G /ci.swap; then
    sudo chmod 600 /ci.swap && sudo mkswap -q /ci.swap && sudo swapon /ci.swap || true
  fi
  df -h / | tail -1; free -g | tail -1
}

nextest() {
  local v=0.9.146 at
  at="$(mktemp -d)"
  curl -sSfL -o "$at/n.tar.gz" \
    "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$v/cargo-nextest-$v-x86_64-unknown-linux-gnu.tar.gz"
  echo "682c21b777c333e96fd532e114d3a5a894e0729ab88d94c0a9f20f8419695428  $at/n.tar.gz" | sha256sum -c -
  tar -xzf "$at/n.tar.gz" -C "$HOME/.cargo/bin"
}

case "${1:-}" in
  short) short ;;
  build) build "$2" ;;
  part) part "$2" "$3" "$4" ;;
  planted) unit python3 -I "$here/planted.py" ;;
  locked) locked ;;
  room) room ;;
  nextest) nextest ;;
  *) sed -n '2,16p' "$0" >&2; exit 2 ;;
esac
