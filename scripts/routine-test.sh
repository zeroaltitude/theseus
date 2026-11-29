#!/usr/bin/env bash
# Run nextest with scratch service state. Arguments are cargo-nextest run arguments.
set -euo pipefail

if [[ -v THESEUS_REAL_SYSTEMD_PROOF ]]; then
  echo "routine-test: run the real systemd proof directly on a disposable host, not in the routine suite" >&2
  exit 2
fi

# Keep the developer's build tools and their caches; HOME below is for the programs under test.
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/theseus-test.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
export HOME="$scratch/home"
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
export XDG_STATE_HOME="$HOME/.local/state" XDG_CACHE_HOME="$HOME/.cache" XDG_RUNTIME_DIR="$scratch/run"
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"

# No inherited socket, config, state, vault or user-manager address. Debug daemons' fallback for the
# system config is a missing fixture file, not the developer's /etc. This is isolation from ambient
# configuration, not a sandbox: tests of service discovery/installation still need their own fixtures.
unset THESEUS_SOCKET THESEUS_CONFIG THESEUS_STATE_DIR THESEUS_OP_TOKEN_FILE OP_SERVICE_ACCOUNT_TOKEN
export THESEUS_TEST_SYSTEM_CONFIG="$scratch/system/theseus.toml"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus" DBUS_SYSTEM_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/system-bus"
unset GIT_CONFIG_GLOBAL GIT_CONFIG_SYSTEM GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS
export GIT_CONFIG_NOSYSTEM=1

if [ "$#" -eq 0 ]; then set -- --workspace; fi
cargo nextest run "$@"
