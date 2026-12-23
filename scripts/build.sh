#!/usr/bin/env bash
# The release build, the one way (theseus-goa8; review 2's SC3): every install,
# and scripts/repro.sh, builds with this, so that a binary is a function of the
# commit and the pinned toolchain (rust-toolchain.toml), and not of the directory
# it was built in or the minute it was built.
#
#   scripts/build.sh [--profile release|release-thin] [cargo build arguments…]
#   scripts/build.sh --shipped   (prints the six packages below, and builds nothing)
#   scripts/build.sh --installed (prints the four binaries an install copies, and builds nothing)
#
#   release       fat LTO and one codegen unit: the install profile and a tagged release (the
#                 default; theseus-o2myi).
#   release-thin  thin LTO and 16 codegen units: the quick build, for a bench, the AWS hand,
#                 or a try-out, never an install (Cargo.toml says why it is not `install`,
#                 and scripts/RELEASES.md, "Releases", has the measurements).
#
# What it builds: the six binaries that ship, theseusd, theseus, theseus-tui, theseus-sim,
# theseus-index, and theseus-lspd, and what they link (theseus-o8nk). The crates still
# waiting for their roadmap rows (judge, exam, mcp, ontology, memory, aws-guard) are
# not compiled. scripts/gate.sh's features phase reads the list (`--shipped`).
#
# Cargo unifies a dependency's features over the packages it builds, so building some
# packages can give a shared crate fewer features than the whole workspace, which the
# gate tests, gives it. For these six it gives none fewer: no waiting crate adds a
# feature to anything they link (checked 2026-10-03 with cargo's unit graph). The
# gate's features phase holds it (theseus-dr2x): it fails naming a crate that does,
# and the feature is then named in the shipped crate that links it, as
# theseus-discord names twilight-gateway's TLS roots.
#
# theseus-sim is built for the size check and the benches, which run the copy in target/, and is not installed
# (theseus-rwpbg.5): an install copies the four `--installed` prints, and a bench tool is run from its target dir.
# theseus-lspd, the language-server broker (issue 143), is not one of the four either: scripts/setup.sh and a self install put it
# beside them where the folder is the person's own, for `theseus lsp setup` (issue 161), which copies it to a stable place for the
# services to run (docs/lsp-service.md). The root helper installs exactly the four.
#
# After the build: the size check (`theseus-sim bench size --check`) on what was just built, below.
#
# A `-p`, `--package`, `--workspace`, or `--all` of your own replaces the six.
#
# What it fixes, beyond the profile:
#   - `--locked`: Cargo.lock is the dependency set, and a build never changes it.
#   - `--remap-path-prefix` for the source tree, the cargo home, the rustup home,
#     and the target directory: rustc writes source paths into panic messages and
#     `file!()`, and a build in another directory would differ in those bytes.
#   - no `.eh_frame` (5.8 MB of theseusd, theseus-rwpbg.5): `-C force-unwind-tables=no` for the crates rustc compiles,
#     and scripts/discard-eh-frame.ld at the link for the rest (std's, the C code's; the flag alone moves 0.05 MB).
#     The release profiles are `panic = "abort"` and stripped, so nothing unwinds and a panic's record (crash.rs:
#     thread, location, message) has no backtrace to lose. What goes: `perf record --call-graph dwarf`, gdb's `bt`, and eBPF stack walks of a
#     live release daemon. (Frame-pointer walks, and a debug or `check` build, which this does not touch, stay.)
#   - SOURCE_DATE_EPOCH, the commit's time, for any build script or tool that
#     wants a clock.
#   - rust-embed's `deterministic-timestamps` (theseusd's manifest): the embedded
#     web files carry no modification time.
# The cockpit's build (crates/theseusd/cockpit/dist) is not committed, and theseusd embeds it only when it is there, so
# this script builds it first, for every profile (`npm ci`, then `npm run build`, in cockpit/), and stops before cargo,
# saying why, when node or npm is missing, a step fails, or no dist/index.html results (the self install, 2026-12-01).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

# The six, one list: `build.sh --shipped` prints it, one package a line, and builds nothing (the gate's features
# phase reads it, theseus-dr2x).
shipped=(theseusd theseus theseus-tui theseus-sim theseus-index theseus-lspd)
if [ "${1:-}" = --shipped ]; then
  printf '%s\n' "${shipped[@]}"
  exit 0
fi

# The four an install copies: the shipped six less theseus-sim and theseus-lspd.
if [ "${1:-}" = --installed ]; then
  printf '%s\n' "${shipped[@]}" | grep -vxE 'theseus-sim|theseus-lspd'
  exit 0
fi

profile=release
while [ $# -gt 0 ]; do
  case "$1" in
    --profile) profile="${2:?--profile needs release or release-thin}"; shift 2 ;;
    *) break ;;
  esac
done
case "$profile" in release | release-thin) ;; *)
  echo "build: no profile $profile (release or release-thin)" >&2
  exit 2
  ;;
esac

# The cockpit, before cargo. theseusd's rust-embed is `allow_missing`, so a binary compiled without crates/theseusd/cockpit/dist
# ships, installs, and serves "the cockpit is not built into this binary" at `/`. The self pipeline's install of 14402c52
# (2026-11-29) was built here, in a fresh tree, and was that binary: this script only told a human to build the cockpit. So
# every profile builds it, and a build that ends with no dist/index.html stops before cargo. node and npm are found on PATH,
# as the gate finds them (a self build's PATH puts its pinned node first: theseus-core's sandbox/self_build.rs), and
# `npm ci --offline` reads npm's cache first and the network second, as the gate does: a self build has no network, so a
# package its cache lacks fails the build here, saying so, and never ships a binary without the cockpit.
cockpit_dist=crates/theseusd/cockpit/dist/index.html
cockpit_log="$(mktemp "${TMPDIR:-/tmp}/theseus-cockpit-build.XXXXXX")"
cockpit_stop() { # the reason, then the end of npm's output: the build stops here, before cargo
  echo "build: $1" >&2
  if [ -s "$cockpit_log" ]; then
    echo "build: the last 40 lines of npm's output:" >&2
    tail -n 40 "$cockpit_log" | sed 's/^/  /' >&2
  fi
  echo "build: stopped before cargo: a theseusd built without the cockpit serves no web UI" >&2
  rm -f "$cockpit_log"
  exit 1
}
cockpit_lacks=""
command -v node >/dev/null 2>&1 || cockpit_lacks=node
command -v npm >/dev/null 2>&1 || cockpit_lacks="${cockpit_lacks:+$cockpit_lacks and }npm"
if [ -n "$cockpit_lacks" ]; then
  cockpit_stop "the cockpit, the web UI theseusd embeds, is built with node and npm, and PATH has no $cockpit_lacks (PATH=$PATH): put the pinned node first on PATH (NODE_PIN in crates/theseus-core/src/sandbox/self_build.rs; nvm install it)"
fi
echo "build: the cockpit: npm ci, then npm run build, in cockpit/ (node $(node -v), npm $(npm -v))"
if ! (cd cockpit && npm ci --offline --no-audit --no-fund) >"$cockpit_log" 2>&1; then
  echo "build: npm's cache lacks a package, or cannot install it; installing over the network (npm ci)"
  (cd cockpit && npm ci --no-audit --no-fund) >>"$cockpit_log" 2>&1 ||
    cockpit_stop "\`npm ci\` failed in cockpit/ (a self build has no network, so a package npm's cache lacks is refused)"
fi
(cd cockpit && npm run -s build) >>"$cockpit_log" 2>&1 || cockpit_stop "\`npm run build\` failed in cockpit/"
[ -f "$cockpit_dist" ] ||
  cockpit_stop "\`npm run build\` passed in cockpit/, but $cockpit_dist, the shell theseusd embeds, is not there: vite.config.ts's outDir and theseusd's web.rs must name the same directory"
rm -f "$cockpit_log"
echo "build: the cockpit is built: $cockpit_dist"

root="$(pwd -P)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
# Later mappings win, so the target directory, which usually sits inside the
# tree, comes after it.
flags="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup"
flags="$flags --remap-path-prefix=$root=/theseus --remap-path-prefix=$target_dir=/target -C force-unwind-tables=no"
# The flag reaches only the crates rustc compiles; the precompiled std and the C code keep theirs, so the link drops the
# section whole (scripts/discard-eh-frame.ld), given with -T: GNU ld refuses an INSERT script passed as a bare input.
flags="$flags -C link-arg=-T -C link-arg=$root/scripts/discard-eh-frame.ld"
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$flags"
# The commit's time; a tree with no history (a `git archive`) is given it.
: "${SOURCE_DATE_EPOCH:=$(git log -1 --format=%ct 2>/dev/null || echo 0)}"
export SOURCE_DATE_EPOCH

pkgs=()
for p in "${shipped[@]}"; do pkgs+=(-p "$p"); done
for arg in "$@"; do
  case "$arg" in -p | -p?* | --package | --package=* | --workspace | --all) pkgs=() ;; esac
done
# The tree's identity and the size row's label are taken BEFORE the build, and the identity is compared after it: a tree
# that moves mid-build (a checkout, a reset, an edit) used to be stamped and labelled as the moved tree. A `git archive`
# tree has no .git, so both stamps read `none clean` and agree.
stamp_before="$(scripts/tree-stamp.sh)"
label_before="$(git rev-parse --abbrev-ref HEAD 2>/dev/null || echo detached) $(git describe --always --dirty 2>/dev/null || echo none) size:$profile"
cargo build --locked --profile "$profile" "${pkgs[@]}" "$@"

# The size check (theseus-2m7jg): a release binary exists only here, so this is where its size is judged. The
# stamp (scripts/tree-stamp.sh, and theseusd's byte count) is the build's proof of its tree, which the gate's size
# phase reads. Growth of more than 1 MB over the last recorded size of this profile fails the build; §9's 60 MB is
# printed with its gap and fails nothing. THESEUS_SIZE_ACCEPT_GROWTH=1 records the growth as accepted.
out="$target_dir/$profile"
stamp_after="$(scripts/tree-stamp.sh)"
if [ "$stamp_after" != "$stamp_before" ]; then
  rm -f "$out/.theseus-build-stamp"
  echo "build: the tree moved during the build, so no stamp is written and no size row is recorded:" >&2
  echo "build:   before: $stamp_before ($label_before)" >&2
  echo "build:   after:  $stamp_after" >&2
  echo "build: what was built is not all of one tree; rerun it on a tree nobody touches" >&2
  exit 1
fi
if [ -f "$out/theseusd" ]; then
  printf '%s %s\n' "$stamp_before" "$(stat -c %s "$out/theseusd")" >"$out/.theseus-build-stamp"
fi
if [ -x "$out/theseus-sim" ] && [ -f "$out/theseusd" ]; then
  accept=()
  [ -z "${THESEUS_SIZE_ACCEPT_GROWTH:-}" ] || accept=(--accept-growth)
  "$out/theseus-sim" bench size --check --dir "$out" \
    --record "${THESEUS_BENCH_HISTORY:-$HOME/.cache/theseus/bench-history.csv}" \
    --label "$label_before" \
    --baseline-tag "size:$profile" ${accept[@]+"${accept[@]}"} || {
    echo "build: the size check failed: a binary grew more than 1 MB over its last recorded size (THESEUS_SIZE_ACCEPT_GROWTH=1 accepts it)" >&2
    exit 1
  }
else
  echo "build: size check skipped: no theseusd and theseus-sim in $out (a build of other packages)"
fi
# STATS.md's sizes (issue 45): a release build, the install profile, records what each crate builds outside the tree,
# for the next landing's count to take (scripts/stats.py --record-sizes; a build of edits records nothing). It never
# fails the build: the record is a size table, and the binaries are what was asked for. Its own words go to a file in
# the build's directory, so a record that fails is the one line below.
if [ "$profile" = release ] && [ -f "$out/.theseus-build-stamp" ]; then
  python3 -I scripts/stats.py --sizes-from "$out" \
    --record-sizes "${THESEUS_STATS_SIZES:-$HOME/.cache/theseus/stats-sizes.md}" >"$out/stats-sizes.log" 2>&1 ||
    echo "build: the sizes were not recorded for STATS.md (scripts/stats.py --record-sizes; why: $out/stats-sizes.log); the build stands" >&2
fi
