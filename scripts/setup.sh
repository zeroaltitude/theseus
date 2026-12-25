#!/usr/bin/env bash
# One command from a checkout to a running daemon (theseus-00me). Theseus is Linux only, by design. In order:
#
#   1. preflight  Linux, not root; your systemd user manager (and linger); cgroup v2; the pinned toolchain
#                 (rust-toolchain.toml) and node 22+ with npm, to build; `op` when the config names op://
#                 references; the token file, if one is named. A FAIL stops the run before anything changes.
#   2. build      scripts/build.sh --profile release: the cockpit (the web UI the daemon embeds), then the six binaries. A build
#                 of this very tree that is there already is not made again.
#   3. install    each binary into the prefix (default ~/.local/bin) by copy-then-rename, so a running daemon
#                 keeps its image until it restarts. A binary that matches the build is left alone. In a git
#                 checkout, also the main-tree guard (scripts/main-tree-guard.sh), which keeps the main working
#                 tree on `main`.
#   4. config     /etc/theseus/theseus.toml (or --config): when there is none, the template cut to what differs
#                 from the defaults (`theseusd example-config --for-this-host`, then `config --sparse`), every [secrets] entry an
#                 op:// placeholder for you to fill in, never a value. /etc/theseus is made once with sudo, owned
#                 by you, 0750, and the file 0640, so nothing later needs sudo. An existing config is never
#                 overwritten: the run says which keys differ from the template instead. A new config also asks
#                 once for the Jev key's reference (theseus-is8t): an op:// reference first, or env:NAME, never the
#                 value. The judge (Jev: which model a message gets, how risky a call is, and the rest) is on exactly when that key
#                 resolves, so skipping the question leaves it off, and the run says so. Non-interactive runs
#                 (--yes, or no terminal) never ask.
#   5. check      `theseusd check`: every secret resolves. A placeholder still in [secrets], or no token file for
#                 the config's op:// references, stops the run here, saying what to do.
#   6. service    scripts/user-service.sh install --yes: the systemd user unit, started (a restart when the
#                 binaries changed under a running service). Then the unit's own checks.
#   7. health     `theseus health` on the daemon's socket.
#
# Run it again at any time: a step whose work is done says so and changes nothing. The how-to is docs/setup.md.
#
# Where there is no config, and neither --config nor a token file is named, it ends after step 3: `theseus init` makes one, and
# needs no 1Password. An installed service's own config, state dir, socket and token file are gone on with. A service whose program
# only an administrator can replace, or whose config is a note in 1Password, is left as it is (KEPT).
#
# For the agent a person already has (issue 168, docs/agent-setup.md): `--plan` says each step as done, to do, or yours, and changes
# nothing; `--plan --json` is the same for a program; `--apply ID` does that plan, asks nothing, and gets Rust, Node and the model
# memory searches with by itself, for this user alone (scripts/setup-plan.sh). It works in the background, and `--wait` says how it
# ended (scripts/setup-run.sh).
#
# Options:
#   --plan [--json]        show the plan, and change nothing
#   --apply ID             do the plan that was shown, without a question; refused when it is another one by now. It
#                          works in the background and comes back at once
#   --wait                 wait for the end of what --apply began, and say how it ended, with its exit status; also
#                          beside --apply ID. Off a terminal it comes back after nine minutes: 4 is not over yet
#   --dry-run              print every step and its commands, and change nothing (the preflight's reads run)
#   --op-token-file FILE   the 1Password service-account token's file, mode 0600 (default $THESEUS_OP_TOKEN_FILE):
#                          the check resolves the config's op:// references with it, and the unit names it
#   --prefix DIR           where the binaries go (default ~/.local/bin)
#   --config PATH          the config file (default: the installed service's, else /etc/theseus/theseus.toml, else
#                          ~/.theseus/theseus.toml)
#   --unit NAME            the user unit (default theseusd). Another name is a second daemon beside yours, and
#   --state-dir DIR          then these two are required, so it never shares your daemon's store
#   --socket PATH            or socket
#   --no-build             install what the target dir's release build holds, without building
#   --yes, -y              never ask a question (the Jev key's): a run with no terminal never does either
#   --jev-key REF          the Jev key's reference, answering that question: op://<vault>/<item>/<field> or
#                          env:NAME, never the value itself ("skip" answers it with no key)
#   --help, -h
#
# It never prints a secret, never stores sudo's password (sudo asks for it itself), and never touches a config
# or a unit it did not make. Exit status: 0 done, or nothing to do; 1 a step failed; 2 a usage error, or a
# plan that is another one by now, or a setup under way; 3 stopped before the service for you to act (fill in the config's secrets, or name a token file), as the last lines say.
set -u
set -o pipefail
exec 3>&1 # "+ command" lines reach the terminal from inside a $(...)

ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
SELF=$0
ME=$(id -un)
MY_GROUP=$(id -gn)
: "${HOME:?HOME is not set}"
# What this script changes of its surroundings, as it was: the work in the background begins with that, so that it finds what this
# run found and says what this run would (scripts/setup-run.sh).
BEFORE=()
for v in THESEUS_CONFIG THESEUS_STATE_DIR THESEUS_SOCKET; do [ -n "${!v+x}" ] || BEFORE+=(-u "$v"); done
for v in THESEUS_CONFIG THESEUS_STATE_DIR THESEUS_SOCKET PATH; do [ -z "${!v+x}" ] || BEFORE+=("$v=${!v}"); done
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
case ${XDG_CONFIG_HOME:-} in
/*) CONFIG_HOME=$XDG_CONFIG_HOME ;;
*) CONFIG_HOME=$HOME/.config ;;
esac
SHIPPED=(theseusd theseus theseus-tui theseus-sim theseus-index theseus-lspd) # scripts/build.sh --shipped
INSTALLED=(theseusd theseus theseus-tui theseus-index)          # scripts/build.sh --installed: theseus-sim is built, not installed
BROKER=theseus-lspd                                             # beside them, for `theseus lsp` (issue 161): not one of the four, and no reason to restart
DEFAULT_CONFIG_FILE=/etc/theseus/theseus.toml
DRY=0
BUILD=1
YES=0
JEV_KEY=""
PLAN=0
JSON=0
APPLY=""
WAITS=0
PHASE=${THESEUS_SETUP_PHASE:-0} # 1: started by --apply, in the background; 2: the work itself
unset THESEUS_SETUP_PHASE
ARGS=("$@")
PREFIX=$HOME/.local/bin
CONFIG=$DEFAULT_CONFIG_FILE
CONFIG_NAMED=0
TOKEN=${THESEUS_OP_TOKEN_FILE:-}
UNIT_NAME=theseusd
STATE_DIR=""
SOCKET_OPT=""
FAILS=0
CHANGED_BINS=0

usage() {
  sed -n '2,/^set -u$/p' "$0" | sed -e '/^set -u$/d' -e 's/^# \{0,1\}//'
}

# --- saying and running (as scripts/user-service.sh does) ---

say() { printf '%s\n' "$*"; }
dry() { [ "$DRY" = 1 ]; }
line() { printf '  %-5s %s\n' "$1" "$2"; }
hint() { printf '        %s\n' "$*"; }
ok() { line ok "$*"; }
info() { line info "$*"; }
warn() { line WARN "$*"; }
fail() {
  line FAIL "$*"
  FAILS=$((FAILS + 1))
}
step() {
  say
  say "== $*"
}

# A word as a shell would take it back: plain characters as they are, anything else in quotes.
shq() {
  case $1 in
  "" | *[!A-Za-z0-9_./:@%+=,-]*) printf "'%s'" "${1//\'/\'\\\'\'}" ;;
  *) printf '%s' "$1" ;;
  esac
}
cmd_text() {
  local out="" a
  for a in "$@"; do out+=" $(shq "$a")"; done
  printf '%s' "${out# }"
}
show() { printf '+ %s\n' "$(cmd_text "$@")" >&3; }
note() { printf '  # %s\n' "$*" >&3; }

# run CMD...: say it, then run it (a dry run only says it).
run() {
  show "$@"
  dry && return 0
  "$@"
}

# Long runs of letters and digits look like a token: never shown, whatever printed them.
mask() { sed -E 's/[A-Za-z0-9_-]{40,}/<masked>/g'; }

stop_here() { # stop_here CODE WORDS...: the last lines of a run that stops early
  local code=$1
  shift
  say
  for w in "$@"; do say "$w"; done
  exit "$code"
}

# --- options ---

# A Jev key's reference: `op://<vault>/<item>/<field>` or `env:NAME`, and nothing else.
jev_reference_ok() {
  case $1 in
  op://*[\<\>\"\ ]* | op://) return 1 ;;
  op://*/*/*) ;;
  env:[A-Za-z_]*) case ${1#env:} in *[!A-Za-z0-9_]*) return 1 ;; esac ;;
  *) return 1 ;;
  esac
  return 0
}

need_value() { [ $# -ge 2 ] && [ -n "$2" ] || {
  echo "$SELF: $1 needs a value (--help lists the options)" >&2
  exit 2
}; }
# The options as given, but for --plan, --json, --apply and --wait: the commands a plan prints repeat them.
GIVEN="" skip=0
for a in "$@"; do
  if [ $skip = 1 ]; then skip=0; continue; fi
  case $a in --plan | --json | --wait) ;; --apply) skip=1 ;; *) GIVEN+=" $(shq "$a")" ;; esac
done
while [ $# -gt 0 ]; do
  case $1 in
  --plan) PLAN=1 ;;
  --json) JSON=1 ;;
  --apply) need_value "$@"; APPLY=$2; YES=1; shift ;;
  --wait) WAITS=1 ;;
  --dry-run) DRY=1 ;;
  --no-build) BUILD=0 ;;
  --yes | -y) YES=1 ;;
  --jev-key) need_value "$@"; JEV_KEY=$2; shift ;;
  --jev-key=*) JEV_KEY=${1#*=} ;;
  --op-token-file) need_value "$@"; TOKEN=$2; shift ;;
  --op-token-file=*) TOKEN=${1#*=} ;;
  --prefix) need_value "$@"; PREFIX=$2; shift ;;
  --prefix=*) PREFIX=${1#*=} ;;
  --config) need_value "$@"; CONFIG=$2; CONFIG_NAMED=1; shift ;;
  --config=*) CONFIG=${1#*=}; CONFIG_NAMED=1 ;;
  --unit) need_value "$@"; UNIT_NAME=$2; shift ;;
  --unit=*) UNIT_NAME=${1#*=} ;;
  --state-dir) need_value "$@"; STATE_DIR=$2; shift ;;
  --state-dir=*) STATE_DIR=${1#*=} ;;
  --socket) need_value "$@"; SOCKET_OPT=$2; shift ;;
  --socket=*) SOCKET_OPT=${1#*=} ;;
  -h | --help)
    usage
    exit 0
    ;;
  *)
    echo "$SELF: unknown option $1 (--help lists them)" >&2
    exit 2
    ;;
  esac
  shift
done

if [ -n "$JEV_KEY" ] && [ "$JEV_KEY" != skip ] && ! jev_reference_ok "$JEV_KEY"; then
  echo "$SELF: --jev-key takes op://<vault>/<item>/<field> or env:NAME (never the key itself), or skip" >&2
  exit 2
fi

if [ "$JSON" = 1 ] && [ "$PLAN" = 0 ] || [ $((PLAN + DRY)) = 2 ] || { [ -n "$APPLY$WAITS" ] && [ "$APPLY$WAITS" != 0 ] && [ $((PLAN + DRY)) != 0 ]; }; then
  echo "$SELF: one of --plan (with --json for a program), --apply ID (with or without --wait), --wait, and --dry-run" >&2
  exit 2
fi

# Paths as a unit needs them: `~` expanded, and absolute.
absolute() {
  local p=$1
  case $p in "~") p=$HOME ;; "~/"*) p=$HOME/${p#"~/"} ;; esac
  case $p in /*) ;; *) p=$PWD/$p ;; esac
  printf '%s' "$p"
}
PREFIX=$(absolute "$PREFIX")
[ -n "$TOKEN" ] && TOKEN=$(absolute "$TOKEN")
[ -n "$STATE_DIR" ] && STATE_DIR=$(absolute "$STATE_DIR")
[ -n "$SOCKET_OPT" ] && SOCKET_OPT=$(absolute "$SOCKET_OPT")
UNIT_NAME=${UNIT_NAME%.service}
case $UNIT_NAME in
"" | *[!A-Za-z0-9._-]*)
  echo "$SELF: --unit '$UNIT_NAME': a unit's name is letters, digits, -, _, and ." >&2
  exit 2
  ;;
esac
UNIT_ARGS=()
if [ "$UNIT_NAME" != theseusd ]; then
  UNIT_ARGS=(--unit "$UNIT_NAME")
  if [ -z "$STATE_DIR" ] || [ -z "$SOCKET_OPT" ]; then
    echo "$SELF: --unit $UNIT_NAME is a second daemon beside yours: give it its own --state-dir and --socket" >&2
    exit 2
  fi
fi
UNIT=$UNIT_NAME.service
UNIT_FILE=$CONFIG_HOME/systemd/user/$UNIT
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}/release

# --- reading the config ---

# The [secrets] entries of a config file, one `name<TAB>value` line each, the value unquoted.
secrets_of() {
  awk '
    /^[[:space:]]*\[/ { t = $0; gsub(/[[:space:]]/, "", t); insec = (t == "[secrets]"); next }
    insec && /^[[:space:]]*[A-Za-z0-9_."-]+[[:space:]]*=/ {
      k = substr($0, 1, index($0, "=") - 1); gsub(/[[:space:]"]/, "", k)
      v = substr($0, index($0, "=") + 1)
      if (match(v, /"[^"]*"/)) v = substr(v, RSTART + 1, RLENGTH - 2); else { gsub(/^[[:space:]]+|[[:space:]].*$/, "", v) }
      print k "\t" v
    }' "$1"
}

# A config document as `[table] key<TAB>value` lines (a multi-line array joined), to compare two by key.
flat() {
  awk '
    function trim(s) { gsub(/^[[:space:]]+|[[:space:]]+$/, "", s); return s }
    /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
    inarr { val = val " " trim($0); if (trim($0) ~ /^\]/) { print tbl key "\t" val; inarr = 0 }; next }
    /^[[:space:]]*\[/ { tbl = trim($0) " "; next }
    index($0, "=") > 0 {
      key = trim(substr($0, 1, index($0, "=") - 1)); val = trim(substr($0, index($0, "=") + 1))
      if (val ~ /^\[/ && val !~ /\][[:space:]]*(#.*)?$/) { inarr = 1; next }
      print tbl key "\t" val
    }' "$1"
}

# What differs between two configs by key (yours, the template's), never a value.
differs() {
  awk -F '\t' '
    FNR == NR { a[$1] = a[$1] "\x1f" $2; next }
    { b[$1] = b[$1] "\x1f" $2 }
    END {
      for (k in a) if (!(k in b)) printf "          only yours:            %s\n", k
      for (k in b) if (!(k in a)) printf "          only the template'"'"'s:  %s\n", k
      for (k in a) if ((k in b) && a[k] != b[k]) printf "          another value:         %s\n", k
    }' <(flat "$1") <(flat "$2") | sort
}

# What the installed service starts with, as systemd reads it: an update goes on with whatever of it no option names.
UNIT_STARTS=$(systemctl --user show --property=ExecStart --value "$UNIT" 2>/dev/null)
UNIT_PROGRAM=$(printf '%s' "$UNIT_STARTS" | sed -n 's/^{ path=\([^;]*[^; ]\) ;.*/\1/p')
. "$ROOT/scripts/exec-flag.sh"
unit_flag() { exec_flag "$UNIT_STARTS" "$1"; } # unit_flag FLAG
UNIT_CONFIG=$(unit_flag --config)
[ -n "$TOKEN" ] || TOKEN=$(unit_flag --op-token-file)
[ -n "$STATE_DIR${THESEUS_STATE_DIR:-}" ] || STATE_DIR=$(unit_flag --state-dir)
[ -n "$SOCKET_OPT${THESEUS_SOCKET:-}" ] || SOCKET_OPT=$(unit_flag --socket)
# The config: the one named, else the service's, else the machine's, else the one `theseus init` writes. A second daemon's is never the
# one in ~/.theseus: that is the first's.
if [ "$CONFIG_NAMED" = 0 ]; then
  if [ -n "$UNIT_CONFIG" ] && [ -e "$UNIT_CONFIG" ]; then CONFIG=$UNIT_CONFIG
  elif [ ! -e "$CONFIG" ] && [ "$UNIT_NAME" = theseusd ] && [ -e "$HOME/.theseus/theseus.toml" ]; then CONFIG=$HOME/.theseus/theseus.toml; fi
fi
CONFIG=$(absolute "$CONFIG")
# The socket: an option's, the shell's, the service's, else the config's own.
if [ -z "$SOCKET_OPT${THESEUS_SOCKET:-}" ] && [ -r "$CONFIG" ]; then
  SOCKET_OPT=$(flat "$CONFIG" | sed -n 's/^\[server\] socket\t"\([^"]*\)".*/\1/p')
  [ -z "$SOCKET_OPT" ] || SOCKET_OPT=$(absolute "$SOCKET_OPT")
fi
SOCKET=${SOCKET_OPT:-${THESEUS_SOCKET:-$HOME/.theseus/theseus.sock}}
# A service that is left as it is, and why. RESTARTS: it runs these programs, so it starts again when they changed.
KEPT="" RESTARTS=0
if [ -e "$UNIT_PROGRAM" ] && ! [ "$UNIT_PROGRAM" -ef "$PREFIX/theseusd" ] && ! [ -w "$(dirname "$UNIT_PROGRAM")" ]; then
  KEPT="its program, $UNIT_PROGRAM, is in a folder only an administrator can write: docs/setup.md, \"A root-owned install\", says how it is renewed"
elif [ "$CONFIG_NAMED" = 0 ] && [ "${UNIT_CONFIG#op://}" != "$UNIT_CONFIG" ]; then
  KEPT="its settings are a note in 1Password"
  ! [ "$UNIT_PROGRAM" -ef "$PREFIX/theseusd" ] && [ "$UNIT_PROGRAM" != "$PREFIX/theseusd" ] || RESTARTS=1
fi
# Whether steps 4 to 7 are this run's: not for a service that is kept, and not on a machine with no settings, unless a config or a
# token file is named: `theseus init` makes them there, and starts Theseus.
SETTINGS=1
if [ -n "$KEPT" ]; then SETTINGS=0
elif [ ! -e "$CONFIG" ] && { [ -n "$APPLY" ] || { [ "$CONFIG_NAMED" = 0 ] && [ -z "$TOKEN" ]; }; }; then SETTINGS=0; fi
TOKEN_ARGS=()
[ -n "$TOKEN" ] && TOKEN_ARGS=(--op-token-file "$TOKEN")

# What the service's daemon is given, as scripts/user-service.sh writes it into the unit: the config by its path
# (so the unit reads it whatever else appears later), the state dir and socket when named, and a PATH that finds
# the installed binaries first.
export THESEUS_CONFIG=$CONFIG
[ -n "$STATE_DIR" ] && export THESEUS_STATE_DIR=$STATE_DIR
[ -n "$SOCKET_OPT" ] && export THESEUS_SOCKET=$SOCKET_OPT
case ":$PATH:" in *":$PREFIX:"*) PREFIX_ON_PATH=1 ;; *) PREFIX_ON_PATH=0 ;; esac
export PATH="$PREFIX:$PATH"

. "$ROOT/scripts/setup-plan.sh"
. "$ROOT/scripts/setup-run.sh"
[ "$PHASE" != 1 ] || run_whole "${ARGS[@]}"
[ "$WAITS" = 0 ] || [ -n "$APPLY" ] || run_wait
# Nothing beside a setup in the background: two would build into one folder.
[ "$PHASE" != 2 ] || work_is_mine
[ "$PHASE" = 2 ] || [ $((PLAN + DRY)) != 0 ] || ! runs_now || run_is_on
use_node
if [ "$PLAN" = 1 ] || [ -n "$APPLY" ]; then
  make_plan
  if [ "$PLAN" = 1 ]; then
    if [ "$JSON" = 1 ]; then plan_json; else plan_text; fi
    exit 0
  fi
  [ "$APPLY" = "$PLAN_ID" ] || stop_here 2 "$APPLY is not the plan any more: something it was made from has changed, and nothing was done. Look at it again: $AGAIN"
  if [ $BLOCKED = 1 ]; then
    plan_left
    stop_here 3 "That comes first, so nothing was done. Then: $AGAIN"
  fi
  case " ${STATES[*]} " in *" to_do "*) ;; *)
    plan_left
    case " ${STATES[*]} " in *" yours "*) stop_here 3 "Nothing else to do here." ;; esac
    stop_here 0 "Nothing to do here." ;;
  esac
  if [ "$PHASE" = 0 ]; then
    run_start "${ARGS[@]}"
    [ "$WAITS" = 0 ] || run_wait
    stop_here 0 "It works in the background now$([ $built = 1 ] || echo "; the build takes $BUILD_TAKES"). Its log, with a line a minute: $RUN_DIR/log" \
      "This waits for its end and says how it ended:" "  $WAIT"
  fi
fi

# ===================================================================================================
say "Theseus setup: Linux only, by design. Every step says what it does; a step already done changes nothing."
dry && say "dry run: every command that would change something is printed with a leading +, and none is run"
say "  checkout:  $ROOT"
say "  binaries:  $PREFIX"
say "  config:    $CONFIG"
say "  unit:      $UNIT ($UNIT_FILE)"
state_said="the [server] state_dir of the config (default ~/.theseus)"
say "  state dir: ${STATE_DIR:-${THESEUS_STATE_DIR:-$state_said}}"
say "  socket:    $SOCKET"
say "  token:     ${TOKEN:-none named}"

# ===================================================================================================
step "1. preflight: is this machine ready?"

os=$(uname -s)
if [ "$os" != Linux ]; then
  fail "platform: $os. Theseus is Linux only, by design (cgroups, namespaces, pidfds, seccomp)"
elif [ "$(id -u)" = 0 ]; then
  fail "platform: you are root. Run it as yourself: the daemon is your user service (sudo is asked for once, for /etc/theseus)"
else
  ok "platform: Linux ($(uname -m)), as $ME"
fi

sys=$(systemctl --user is-system-running 2>&1)
case $sys in
running) ok "systemd: your user manager is running" ;;
degraded) ok "systemd: your user manager is running (degraded: a unit of yours failed; systemctl --user --failed)" ;;
starting | initializing) warn "systemd: your user manager is still starting; the service step waits for it" ;;
*)
  fail "systemd: no user manager answers (systemctl --user is-system-running said: $(printf '%s' "$sys" | head -n 1))"
  [ -n "${XDG_RUNTIME_DIR:-}" ] || hint "XDG_RUNTIME_DIR is not set: log in again, or: export XDG_RUNTIME_DIR=/run/user/$(id -u)"
  grep -qi microsoft /proc/sys/kernel/osrelease 2>/dev/null &&
    hint "on WSL: put systemd=true under [boot] in /etc/wsl.conf, then run \`wsl --shutdown\` from Windows"
  ;;
esac
linger=$(loginctl show-user "$ME" --property=Linger --value 2>/dev/null)
case $linger in
yes) ok "linger: on for $ME (the daemon keeps running when you log out)" ;;
*) info "linger: off for $ME: the service step turns it on (loginctl enable-linger $ME), so the daemon outlives your sessions" ;;
esac

if [ "$(stat -fc %T /sys/fs/cgroup 2>/dev/null)" = cgroup2fs ]; then
  ok "cgroup v2: /sys/fs/cgroup is the unified hierarchy"
else
  fail "cgroup v2: /sys/fs/cgroup is not the unified hierarchy; the kernel's job control needs it"
  hint "boot with systemd.unified_cgroup_hierarchy=1 (every current distribution's default)"
fi

TOOLCHAIN_MISSING=0
if [ "$BUILD" = 1 ]; then
  lacks=$(build_lacks)
  if [ -n "$lacks" ]; then
    fail "packages: the build needs $NEEDS_PACKAGES, and this machine lacks: $lacks"
    hint "$(packages_command)"
  fi
  if [ -n "$APPLY" ]; then
    info "toolchain: Rust $CHANNEL and Node, as the plan says"
  elif ! command -v rustup >/dev/null 2>&1 || ! command -v cargo >/dev/null 2>&1; then
    fail "toolchain: rustup and cargo are not on PATH (nor in ${CARGO_HOME:-$HOME/.cargo}/bin)"
    hint "install rustup (rustup.rs), then run this again: the build installs the pinned release itself"
    hint "or have this script get Rust and Node for you: $AGAIN"
  elif rust_ok; then
    ok "toolchain: $CHANNEL, pinned by rust-toolchain.toml"
  else
    TOOLCHAIN_MISSING=1
    info "toolchain: $CHANNEL (rust-toolchain.toml) is not installed yet: the build installs it (rustup toolchain install)"
  fi
  if node_ok; then
    ok "node: $(node --version) and npm $(npm --version 2>/dev/null) (the cockpit's build)"
  elif [ -z "$APPLY" ]; then
    fail "node: node 22 or later and npm are needed to build the cockpit, the web UI the daemon embeds (here: node $(node --version 2>/dev/null || echo none))"
  fi
else
  info "build: skipped (--no-build): the binaries come from $TARGET"
fi

# The config: is there one, and does it name vault references?
CONFIG_STATE=missing
REFS=0
if [ $SETTINGS = 0 ]; then
  if [ -n "$KEPT" ]; then info "service: $UNIT stays as it is: $KEPT"
  else info "settings: none yet. \`theseus init\` makes them when the programs are there"; fi
else
  if [ -e "$CONFIG" ]; then
    if [ -f "$CONFIG" ] && [ -r "$CONFIG" ]; then
      CONFIG_STATE=present
      mode=$(stat -c %a "$CONFIG")
      owner=$(stat -c %U "$CONFIG")
      ok "config: $CONFIG exists ($owner, mode $mode): it is left as it is"
      case $mode in *[2367]? | *?[1-7]) warn "config: mode $mode lets others read or write it: chmod 640 $CONFIG" ;; esac
    else
      fail "config: $CONFIG is there but is not a file you can read"
    fi
  else
    cdir=$(dirname "$CONFIG")
    if [ -d "$cdir" ]; then
      if [ -w "$cdir" ]; then
        info "config: $CONFIG does not exist: it is written from the template into $cdir"
      else
        fail "config: $cdir is not yours to write: sudo chown $ME:$MY_GROUP $cdir && sudo chmod 750 $cdir, or name another --config"
      fi
    else
      up=$cdir
      while [ ! -d "$up" ]; do up=$(dirname "$up"); done
      if [ -w "$up" ]; then
        info "config: $CONFIG does not exist: $cdir is made (0750), and the template written into it"
      elif command -v sudo >/dev/null 2>&1; then
        info "config: $CONFIG does not exist, and $up is root's: $cdir is made once with sudo, owned by you"
        hint "(sudo install -d -o $ME -g $MY_GROUP -m 0750 $cdir; sudo asks for your password itself, and nothing keeps it)"
      else
        fail "config: $cdir must be made as root, and there is no sudo: make it yourself, once:"
        hint "install -d -o $ME -g $MY_GROUP -m 0750 $cdir   (as root), then run this again"
      fi
    fi
  fi
  if [ "$CONFIG_STATE" = present ]; then
    REFS=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^op:\/\// { n++ } END { print n + 0 }')
  fi
  if command -v op >/dev/null 2>&1; then
    ok "op: $(command -v op) (the daemon reads the vault through it)"
  elif [ "$CONFIG_STATE" = present ] && [ "$REFS" -gt 0 ]; then
    fail "op: the 1Password CLI is not on PATH, and the config names $REFS op:// reference(s): the daemon reads them through it"
  elif [ "$CONFIG_STATE" = present ]; then
    info "op: not on PATH, and not needed: the config names no op:// reference"
  else
    warn "op: the 1Password CLI is not on PATH: install it before you fill in the template's op:// references"
  fi

  # The token file, by `stat` alone, as the unit's installer checks it: never opened here.
  if [ -n "$TOKEN" ]; then
    if fields=$(LC_ALL=C stat -c '%F|%u|%a|%s' -- "$TOKEN" 2>&1); then
      IFS='|' read -r type owner mode size <<<"$fields"
      bits=$((8#$mode))
      if [ "$type" != "regular file" ]; then
        fail "token file: $TOKEN is not a regular file ($type)"
      elif [ "$owner" != "$(id -u)" ]; then
        fail "token file: $TOKEN is owned by uid $owner, not by you"
      elif [ $((bits & ~8#600)) != 0 ] || [ $((bits & 8#400)) = 0 ]; then
        fail "token file: $TOKEN has mode $mode: it must be 0600 (chmod 600 $TOKEN)"
      elif [ "$size" = 0 ]; then
        fail "token file: $TOKEN is empty"
      else
        ok "token file: $TOKEN (yours, mode $(printf '%04o' "$bits"), not empty)"
      fi
    else
      fail "token file: $TOKEN cannot be examined ($(printf '%s' "$fields" | head -n 1))"
    fi
  else
    [ "$CONFIG_STATE" = present ] && [ "$REFS" = 0 ] ||
      info "token file: none named (--op-token-file FILE): the run stops after the config, before the check and the service"
  fi
fi

if [ "$PREFIX_ON_PATH" = 0 ]; then
  warn "PATH: $PREFIX is not on your PATH: add it in your profile, so your shells find theseus (the unit gets it)"
fi
if [ "$CONFIG" = "$DEFAULT_CONFIG_FILE" ] && [ -e "$HOME/.theseus/theseus.toml" ]; then
  info "note: ~/.theseus/theseus.toml exists, and a theseusd you start by hand without --config reads it first;"
  hint "the unit names $CONFIG itself"
fi

if [ $FAILS -gt 0 ]; then
  stop_here 1 "Not set up: fix the FAIL lines above (nothing was changed), then run this again."
fi

# ===================================================================================================
step "2. build: the cockpit, then the six binaries (release)"
if [ "$BUILD" = 0 ]; then
  info "skipped (--no-build)"
elif is_built; then
  ok "$TARGET holds the build of this checkout: nothing to build"
else
  cd "$ROOT" || exit 1
  if [ -n "$APPLY" ]; then
    get_tools || stop_here 1 "Not set up: Rust or Node did not install (above). $AGAIN shows what is left."
  elif [ "$TOOLCHAIN_MISSING" = 1 ]; then
    run rustup toolchain install || stop_here 1 "Not set up: the pinned toolchain did not install (above)."
  fi
  run scripts/build.sh --profile release || stop_here 1 "Not set up: the build failed (above)."
  dry && note "cargo builds what changed; a second run finds everything fresh"
fi
if ! dry; then
  for b in "${SHIPPED[@]}"; do
    [ -x "$TARGET/$b" ] || stop_here 1 "Not set up: $TARGET/$b is missing: build first (scripts/build.sh --profile release)."
  done
fi

# ===================================================================================================
step "3. install: the binaries into $PREFIX, each by copy-then-rename"
if [ ! -d "$PREFIX" ]; then run mkdir -p "$PREFIX" || exit 1; fi
same=0
for b in "${INSTALLED[@]}"; do
  if dry; then
    show install -m 0755 "$TARGET/$b" "$PREFIX/.$b.new"
    show mv -f "$PREFIX/.$b.new" "$PREFIX/$b"
    continue
  fi
  if cmp -s "$TARGET/$b" "$PREFIX/$b"; then
    same=$((same + 1))
    continue
  fi
  run install -m 0755 "$TARGET/$b" "$PREFIX/.$b.new" && run mv -f "$PREFIX/.$b.new" "$PREFIX/$b" ||
    stop_here 1 "Not set up: $b did not install (above)."
  CHANGED_BINS=$((CHANGED_BINS + 1))
done
if ! dry && ! cmp -s "$TARGET/$BROKER" "$PREFIX/$BROKER"; then
  run install -m 0755 "$TARGET/$BROKER" "$PREFIX/.$BROKER.new" && run mv -f "$PREFIX/.$BROKER.new" "$PREFIX/$BROKER" ||
    stop_here 1 "Not set up: $BROKER did not install (above)."
fi
if dry; then
  note "each one only if it differs from the build (cmp): a binary that matches is left alone; $BROKER too"
elif [ $CHANGED_BINS = 0 ]; then
  ok "all ${#INSTALLED[@]} match the build: nothing to install"
else
  ok "installed $CHANGED_BINS ($same already matched): $("$PREFIX/theseusd" --version 2>/dev/null)"
fi
THESEUSD=$PREFIX/theseusd
# The main working tree stays on `main` (issue 15): installs build from it, and agents once checked it out onto a
# builder's commit twice in an evening. A hook of someone else's in the way is said, never replaced.
# A plan's run leaves it out: a plan does not show it, and a checkout made to set Theseus up needs none.
if [ -z "$APPLY" ] && git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
  if dry; then
    show "$ROOT/scripts/main-tree-guard.sh" install
  elif guard=$("$ROOT/scripts/main-tree-guard.sh" install); then
    ok "$guard"
  else
    warn "$guard"
  fi
fi

# What memory finds things by their meaning with: the plan's own step. Theseus works without it, so a download that fails stops nothing.
if [ "$MODEL_LACKS" = 1 ] && [ -n "$APPLY" ]; then
  if get_model; then
    ok "memory's model is in $MODEL_DIR"
  else
    warn "memory's model did not come, so memory finds things by their words alone. $AGAIN has it as to do, for another day"
  fi
fi

if [ -n "$KEPT" ]; then
  if [ $RESTARTS = 1 ] && systemctl --user is-active "$UNIT" >/dev/null 2>&1 && { dry || [ $CHANGED_BINS -gt 0 ] || runs_old; }; then
    run "$ROOT/scripts/user-service.sh" ${UNIT_ARGS[@]+"${UNIT_ARGS[@]}"} restart || stop_here 1 "Not set up: the restart failed (above)."
  fi
  info "$UNIT stays as it is: $KEPT"
  # Its own setup's program is renewed all the same, as at the end of step 7.
  dry || [ "$UNIT_NAME" != theseusd ] || "$PREFIX/$BROKER" update | sed 's/^/  /'
  stop_here 0 "$(dry && echo "(dry run) Nothing was changed." || echo "Done: the programs are in $PREFIX.")"
elif [ $SETTINGS = 0 ] && dry; then
  stop_here 0 "(dry run) Nothing was changed. After a real run, \`theseus init\` makes the settings and starts Theseus."
elif [ $SETTINGS = 0 ]; then
  if second_config; then stop_here 3 "The programs are in $PREFIX. There are no settings at $CONFIG yet. This writes them from the template:" "  scripts/setup.sh$GIVEN"; fi
  stop_here 3 "The programs are in $PREFIX. Theseus has no settings yet. Next:" "  $(shq "$PREFIX/theseus") init$([ -z "$APPLY" ] || echo " --plan")"
fi

# ===================================================================================================
step "4. config: $CONFIG"
# The template, cut to what differs from the defaults, with the operator's projects dir: what a new config is,
# and what an existing one is compared with. Every [secrets] entry is an op:// placeholder: asserted.
# The template is the one for this host: the sandbox is the default only where its self-test runs a job here, and
# the line that says which, and why, goes into the header. An existing config is compared with the same template, so
# a config this script wrote is never reported as differing from the one it was written from.
cut_template() { # cut_template DIR: writes DIR/template.toml, DIR/config.toml
  "$THESEUSD" example-config --for-this-host >"$1/template.toml" 2>"$1/host.err" &&
    env -u OP_SERVICE_ACCOUNT_TOKEN -u THESEUS_OP_TOKEN_FILE "$THESEUSD" --config "$1/template.toml" config --sparse \
      >"$1/sparse.toml" 2>"$1/sparse.err" || {
    say "the template did not cut: $(tail -n 3 "$1/sparse.err" | mask)"
    return 1
  }
  {
    echo "# Theseus's config on this machine, written by scripts/setup.sh on $(date '+%Y-%m-%d %H:%M %Z') from the template"
    echo "# (\`theseusd example-config\`), cut to what differs from the defaults: \`theseusd example-config\` documents"
    echo "# every key. Each [secrets] entry is an op:// reference, never a value: put your own vault's in place of"
    echo "# each placeholder (op://<vault>/<item>/<field>), or, for a service you don't use, delete its line and turn"
    echo "# that part off in its own table (for Discord, [discord] enabled = false)."
    grep '^L1, the sandbox' "$1/host.err" | sed 's/^/# /'
    awk '
      /^\[/ { intools = ($0 == "[tools]") }
      intools && /^projects_dir[[:space:]]*=/ { print "projects_dir = \"~/projects\""; next }
      { print }' "$1/sparse.toml"
  } >"$1/config.toml"
  # No value is ever written: every secret is a placeholder reference, and nothing anywhere looks like a token.
  local bad
  bad=$(secrets_of "$1/config.toml" | awk -F '\t' '$2 !~ /^op:\/\/<[^>]+>\/<[^>]+>\/./ { print $1 }')
  if [ -n "$bad" ]; then
    say "refused: a [secrets] entry is not an op:// placeholder: $(printf '%s ' $bad)"
    return 1
  fi
  if grep -Eq '[A-Za-z0-9_+/=-]{40,}' "$1/config.toml"; then
    say "refused: the config holds a run of 40 or more characters that could be a token"
    return 1
  fi
  # It loads, as the daemon will read it.
  env -u OP_SERVICE_ACCOUNT_TOKEN -u THESEUS_OP_TOKEN_FILE "$THESEUSD" --config "$1/config.toml" config --sparse \
    >/dev/null 2>"$1/load.err" || {
    say "the new config does not load: $(tail -n 3 "$1/load.err" | mask)"
    return 1
  }
}

# jev_key_answer: the Jev key's reference, from --jev-key or one question; prints it, or `skip`, or nothing when
# there was no question. A value, or anything that could be one, is refused (and asked again, up to three times),
# so a secret is never typed into the config. Asked only on a terminal and without --yes.
jev_key_answer() {
  local ans=$JEV_KEY tries=0
  if [ -z "$ans" ] && [ "$YES" = 0 ] && [ -t 0 ]; then
    say "  Jev's key: Jev routes each message to the model and effort it needs, and judges the turns' work" >&3
    say "  (docs/technical-overview.md). The judge turns on exactly when its key resolves, and stays off without it." >&3
    while [ "$tries" -lt 3 ]; do
      printf '  Jev key reference (op://<vault>/<item>/<field>, or env:NAME; empty to skip): ' >&3
      IFS= read -r ans || ans=""
      [ -z "$ans" ] && ans=skip
      jev_reference_ok "$ans" || [ "$ans" = skip ] && break
      say "  not a reference (never type the key itself): use op://<vault>/<item>/<field> or env:NAME" >&3
      ans=skip
      tries=$((tries + 1))
    done
  fi
  [ -z "$ans" ] && return 1
  printf '%s' "$ans"
}
# set_jev_key DIR ANSWER: writes the answer into DIR/config.toml's [secrets]: the reference, or (skip) no entry.
set_jev_key() {
  awk -v ref="$2" '
    /^\[/ { insec = ($0 == "[secrets]") }
    insec && /^jev_api_key[[:space:]]*=/ { if (ref != "skip") print "jev_api_key = \"" ref "\""; next }
    { print }' "$1/config.toml" >"$1/config.jev" && mv -f "$1/config.jev" "$1/config.toml"
}

if [ "$CONFIG_STATE" = present ]; then
  if dry; then
    note "it exists, so it is left as it is; a real run says which keys differ from the template (never a value)"
  else
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    if cut_template "$work" &&
      env -u OP_SERVICE_ACCOUNT_TOKEN -u THESEUS_OP_TOKEN_FILE "$THESEUSD" --config "$CONFIG" config --sparse \
        >"$work/yours.toml" 2>"$work/yours.err"; then
      d=$(differs "$work/yours.toml" "$work/config.toml")
      if [ -z "$d" ]; then
        ok "it exists, and says what the template says: nothing to do"
      else
        ok "it exists: left as it is. Where it differs from the template (keys only; values are never shown):"
        printf '%s\n' "$d"
      fi
    else
      fail "it exists, but does not load: $(tail -n 3 "$work/yours.err" 2>/dev/null | mask)"
      stop_here 1 "Not set up: fix $CONFIG (\`theseusd --config $CONFIG config\` says why), then run this again."
    fi
  fi
else
  cdir=$(dirname "$CONFIG")
  if [ ! -d "$cdir" ]; then
    up=$cdir
    while [ ! -d "$up" ]; do up=$(dirname "$up"); done
    if [ -w "$up" ]; then
      run install -d -m 0750 "$cdir" || stop_here 1 "Not set up: $cdir could not be made."
    else
      say "$cdir is made once with sudo, because $up is root's. It will be yours ($ME:$MY_GROUP, 0750), so nothing"
      say "later needs sudo. sudo asks for your password itself; this script never sees or keeps it."
      run sudo install -d -o "$ME" -g "$MY_GROUP" -m 0750 "$cdir" ||
        stop_here 1 "Not set up: sudo did not make $cdir. Make it yourself, once, then run this again:" \
          "  sudo install -d -o $ME -g $MY_GROUP -m 0750 $cdir"
    fi
  fi
  if dry; then
    show "$THESEUSD" example-config --for-this-host
    show "$THESEUSD" --config TEMPLATE config --sparse
    note "the sandbox is the default (default = \"l1\") only where its self-test runs a job on this host, and l0 with the reason otherwise"
    note "the template cut to what differs from the defaults, [tools] projects_dir set to ~/projects, a header"
    note "asserted before anything is written: every [secrets] entry is an op:// placeholder, and no token-like text"
    note "then, on a terminal and without --yes, one question: the Jev key's reference (op:// or env:NAME, never the value)"
    show install -m 0640 CONFIG.new "$CONFIG"
  else
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cut_template "$work" || stop_here 1 "Not set up: the config was not written (above)."
    info "sandbox: $(grep '^L1, the sandbox' "$work/host.err" || echo 'the template did not say whether L1 runs here; the default stays l0')"
    jev=$(jev_key_answer) || jev=""
    case $jev in
    "") info "Jev: not asked. The config keeps its jev_api_key placeholder, so the judge stays off until you put the key's reference there (or pass --jev-key)" ;;
    skip)
      set_jev_key "$work" skip
      info "Jev: skipped. The judge stays off, and health says why; add jev_api_key under [secrets] and restart, and it turns on" ;;
    *)
      set_jev_key "$work" "$jev"
      info "Jev: the key is $jev; the judge turns on when it resolves" ;;
    esac
    install -m 0640 "$work/config.toml" "$CONFIG.new" && mv -f "$CONFIG.new" "$CONFIG" ||
      stop_here 1 "Not set up: $CONFIG could not be written."
    names=$(secrets_of "$CONFIG" | cut -f1 | tr '\n' ' ')
    ok "wrote $CONFIG ($(stat -c '%U:%G %a' "$CONFIG"), $(wc -l <"$CONFIG") lines): $(secrets_of "$CONFIG" | wc -l) secrets, each an op:// placeholder"
    hint "${names% }"
    CONFIG_STATE=written
  fi
fi

# ===================================================================================================
step "5. check: every secret resolves"
if dry; then
  show "$THESEUSD" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} --config "$CONFIG" check
  note "not run while a [secrets] entry is still a placeholder, or the config names op:// references and no token file is named"
else
  placeholders=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^op:\/\/<|^op:\/\/[^\/]*\/</ { print $1 }' | tr '\n' ' ')
  refs=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^op:\/\// { print $1 }' | tr '\n' ' ')
  if [ -n "$placeholders" ]; then
    info "the config's [secrets] still holds placeholders: ${placeholders% }"
    again="run this again."
    [ -n "$TOKEN" ] || again="run this again with --op-token-file FILE (a file, mode 0600, that holds the service account's token)."
    stop_here 3 "Stopped before the check and the service: your turn. In $CONFIG, put your own vault's" \
      "op://<vault>/<item>/<field> in place of each placeholder, or, for a service you don't use, delete its line and" \
      "turn that part off in its own table (for Discord, [discord] enabled = false). Then $again"
  fi
  if [ -n "$refs" ] && [ -z "$TOKEN" ]; then
    info "the config names op:// references, which a token would resolve: ${refs% }"
    stop_here 3 "Stopped before the check and the service: name the 1Password service account's token file," \
      "  scripts/setup.sh$GIVEN --op-token-file FILE" \
      "(a file only you can read, mode 0600; docs/user-service.md shows how to make one)."
  fi
  # A variable is the service's own (env:NAME): where this shell has it not, only the service's start can tell.
  unset_here=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^env:/ { print substr($2, 5) }' | while read -r v; do [ -n "${!v:-}" ] || printf '%s ' "$v"; done)
  if [ -n "$unset_here" ]; then
    info "not checked here: ${unset_here% } is not set in this shell. Only the service can say whether it has it: see step 7"
  else
    show "$THESEUSD" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} --config "$CONFIG" check
    out=$(THESEUS_LOG=warn NO_COLOR=1 "$THESEUSD" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} --config "$CONFIG" check 2>&1)
    rc=$?
    if [ $rc != 0 ]; then
      printf '%s\n' "$out" | mask | tail -n 12 | sed 's/^/        /'
      stop_here 1 "Not set up: the check failed (above). Fix $CONFIG, then run this again."
    fi
    printf '%s\n' "$out" | mask | sed 's/^/        /'
    ok "the config loads, and every secret resolves"
  fi
fi

# ===================================================================================================
step "6. service: $UNIT"
us=("$ROOT/scripts/user-service.sh" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} ${UNIT_ARGS[@]+"${UNIT_ARGS[@]}"})
if dry; then
  show "${us[@]}" install --yes
  note "or, when the unit already matches the plan and its daemon answers: nothing, or a restart if a binary changed"
  note "what it would do, from its own dry run:"
  "${us[@]}" --dry-run install 2>&1 | sed 's/^/    /'
else
  unit_matches() { "$THESEUSD" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} install --user ${UNIT_ARGS[@]+"${UNIT_ARGS[@]}"} --check >/dev/null 2>&1; }
  matches=0
  unit_matches && matches=1
  state=$(systemctl --user is-active "$UNIT" 2>/dev/null)
  answers=0
  timeout 5 "$PREFIX/theseus" --socket "$SOCKET" health >/dev/null 2>&1 && answers=1
  if [ $matches = 1 ] && [ "$state" = active ] && [ $answers = 1 ] && [ $CHANGED_BINS = 0 ] && ! runs_old; then
    ok "the unit matches the plan, is active, and its daemon answers on $SOCKET: nothing to do"
  elif [ $matches = 1 ] && [ "$state" = active ]; then
    info "the unit matches the plan and is active, and its programs changed or it does not answer: a restart runs the new ones"
    run "${us[@]}" restart || stop_here 1 "Not set up: the restart failed (above; ${us[*]} logs)."
  else
    # A service that runs and hangs does not answer it: the restart below is what it needs, once its unit is written.
    run "${us[@]}" install --yes || { [ "$state" = active ] && unit_matches; } || stop_here 1 "Not set up: the service did not install (above)."
    # Its start does nothing to a service that runs already: that one goes on with the old programs and the old unit.
    [ "$state" != active ] || run "${us[@]}" restart || stop_here 1 "Not set up: the restart failed (above; ${us[*]} logs)."
  fi
  # The unit's own checks: no stop hook (theseus-gyin), and a stop that signals the daemon alone, so running jobs finish.
  if grep -q '^ExecStopPost=' "$UNIT_FILE"; then
    fail "unit: $UNIT_FILE has a stop hook: run ${us[*]} install --yes"
  elif ! grep -q '^KillMode=process' "$UNIT_FILE"; then
    fail "unit: $UNIT_FILE has no KillMode=process"
  else
    ok "unit: no stop hook, KillMode=process"
  fi
  [ $FAILS = 0 ] || stop_here 1 "Not set up: the unit is not as it should be (above)."
fi

# ===================================================================================================
step "7. health: what the daemon says of itself"
if dry; then
  show "$PREFIX/theseus" --socket "$SOCKET" health
  note "repeated for up to 40 s, until its secrets have resolved"
  say
  say "(dry run) Nothing was changed."
  exit 0
fi
h=""
for _ in $(seq 1 40); do
  if now=$(timeout 5 "$PREFIX/theseus" --socket "$SOCKET" health 2>/dev/null); then
    h=$now
    case $h in *$'\n'"secrets: resolving"*) ;; *) break ;; esac
  fi
  sleep 1
done
if [ -z "$h" ]; then
  stop_here 1 "Not set up: nothing answers on $SOCKET (${us[*]} status, or ${us[*]} logs)."
fi
printf '%s\n' "$h" | mask | grep -E '^(features:|theseus |startup:|config:|secrets:|sandbox:|index:|discord:)' | cut -c1-240 | sed 's/^/  /'
say "  unit: $(systemctl --user show "$UNIT" -p ActiveState -p SubState -p MainPID | tr '\n' ' ')"
# The language servers' program (issue 161), when `theseus lsp setup` put it there and this build's is newer.
[ "$UNIT_NAME" = theseusd ] && "$PREFIX/$BROKER" update | sed 's/^/  /'
cli=theseus
[ -n "$SOCKET_OPT" ] && cli="theseus --socket $SOCKET_OPT"
say
say "Done: theseusd runs as the user service $UNIT, from $PREFIX, on $CONFIG."
say "  talk to it:        $cli ask \"Hello! What can you do?\"   ($cli tui: every session at once)"
say "  code questions:    theseus lsp setup   (language servers, sized to this machine)"
say "  the service:       scripts/user-service.sh${UNIT_ARGS[*]:+ ${UNIT_ARGS[*]}} status, logs, or restart (docs/user-service.md)"
again="this same command again"
[ -z "$APPLY" ] || again="$AGAIN, then --apply ID and --wait"
say "  after a git pull:  $again: it builds, installs, and restarts what changed"
