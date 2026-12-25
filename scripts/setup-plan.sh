# shellcheck shell=bash
# scripts/setup.sh's plan (issue 168), read by it: what this machine has, what the setup would do, and what is the person's own. The
# steps are `theseus_protocol::setup`'s (SETUPS there lists their names), as every setup of Theseus prints them, written by hand here
# because nothing is built yet: a test reads the JSON back as that type. Reading this file does nothing; setup.sh calls what is in it.

NEEDS_DISK=20  # GB, for the build beside the checkout
NEEDS_MEMORY=8 # GB, swap counted: the link of theseusd
AGAIN="scripts/setup.sh$GIVEN --plan"
NEEDS_PACKAGES="a C and C++ compiler, make, cmake, and curl to get Rust and Node with"

# What the build needs: the pinned Rust, and Node 22 or later. A pinned Node that a setup put in ~/.nvm counts, PATH or not.
CHANNEL=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml" | head -n 1)
NODE_PIN=$(sed -n 's/^pub const NODE_PIN: &str = "\(.*\)";/\1/p' "$ROOT/crates/theseus-core/src/sandbox/self_build.rs")
PINNED_NODE=$HOME/.nvm/versions/node/v$NODE_PIN/bin
rust_ok() { rustup toolchain list 2>/dev/null | grep -c "^$CHANNEL-" >/dev/null; } # -c reads to the end: a list cut short fails
node_ok() {
  local v
  v=$(node --version 2>/dev/null) && command -v npm >/dev/null 2>&1 && v=${v#v} && [ "${v%%.*}" -ge 22 ] 2>/dev/null
}
use_node() { node_ok || ! [ -x "$PINNED_NODE/node" ] || export PATH="$PINNED_NODE:$PATH"; }

# The system's packages the build needs and this machine lacks: their commands, then the one command that gets them.
build_lacks() {
  local c out=""
  for c in cc c++ make cmake; do command -v $c >/dev/null 2>&1 || out+=" $c"; done
  # curl only for a plan's own fetching: a plain run gets nothing with it.
  [ "$PLAN$APPLY" = 0 ] || { rust_ok && node_ok; } || command -v curl >/dev/null 2>&1 || out+=" curl"
  printf '%s' "${out# }"
}
packages_command() {
  if command -v apt-get >/dev/null 2>&1; then echo "sudo apt-get update && sudo apt-get install -y build-essential cmake curl ca-certificates"
  elif command -v dnf >/dev/null 2>&1; then echo "sudo dnf install -y gcc gcc-c++ make cmake curl"
  elif command -v pacman >/dev/null 2>&1; then echo "sudo pacman -S --needed base-devel cmake curl"
  elif command -v zypper >/dev/null 2>&1; then echo "sudo zypper install -y gcc gcc-c++ make cmake curl"
  fi
}
# The model memory finds things by their meaning with, its files and their sums: as crates/theseus-index/src/embedder.rs names them,
# which checks them again each time it reads them. A file is put in its place only once it has its sum, so one that is there is whole.
model_says() { sed -n "s/^ *$1: \"\([^\"]*\)\".*/\1/p" "$ROOT/crates/theseus-index/src/embedder.rs" | head -n 1; }
# Its folder, by the settings; nothing where they can't be read here, have no index, or name it with a variable.
model_dir() {
  local d=""
  case $UNIT_CONFIG in op://*) [ $CONFIG_NAMED = 1 ] || return ;; esac
  if [ -r "$CONFIG" ]; then
    flat "$CONFIG" | grep -c '^\[index\] enabled.false' >/dev/null && return
    d=$(flat "$CONFIG" | sed -n "s/^\[index\] weights_dir\t[\"']\([^\"']*\)[\"'].*/\1/p")
  fi
  case $d in *\$*) return ;; esac
  printf '%s/%s' "$(absolute "${d:-~/.cache/theseus/models}")" "$(model_says name)"
}
has_model() { [ -s "$MODEL_DIR/model.safetensors" ] && [ -s "$MODEL_DIR/tokenizer.json" ]; }
linger_on() { [ "$(loginctl show-user "$ME" --property=Linger --value 2>/dev/null)" = yes ]; }

# Whether the target dir's release build is of this very tree, by the proof build.sh leaves beside it: the commit, what is changed
# beside it, and theseusd's size.
is_built() {
  local b
  git -C "$ROOT" rev-parse HEAD >/dev/null 2>&1 || return 1 # no commit to go by: cargo decides
  for b in "${SHIPPED[@]}"; do [ -x "$TARGET/$b" ] || return 1; done
  [ "$("$ROOT/scripts/tree-stamp.sh" 2>/dev/null) $(stat -c %s "$TARGET/theseusd")" = "$(cat "$TARGET/.theseus-build-stamp" 2>/dev/null)" ]
}
is_placed() {
  local b
  for b in "${INSTALLED[@]}" "$BROKER"; do cmp -s "$TARGET/$b" "$PREFIX/$b" || return 1; done
}

# Whether the service's process still runs a program that has been replaced since, or settings, or bindings, that were written since.
runs_old() {
  local pid since f
  since=$(systemctl --user show --property=ActiveEnterTimestamp --value "$UNIT" 2>/dev/null)
  if [ -n "$since" ] && since=$(date -d "$since" +%s 2>/dev/null); then
    for f in "$CONFIG" "${STATE_DIR:-$HOME/.theseus}/bindings.toml"; do
      [ $SETTINGS = 0 ] || [ "$(stat -c %Y "$f" 2>/dev/null || echo 0)" -le "$since" ] || return 0
    done
  fi
  pid=$(systemctl --user show --property=MainPID --value "$UNIT" 2>/dev/null)
  case $(readlink "/proc/${pid:-0}/exe" 2>/dev/null) in *" (deleted)") return 0 ;; esac
  return 1
}
# Whether a Theseus answers that is not the service's: one started by hand. CLI is the first `theseus` there is to ask with.
by_hand() {
  [ "$1" != active ] || return 1
  for CLI in "$PREFIX/theseus" "$TARGET/theseus" "$(command -v theseus)"; do [ -x "$CLI" ] && break; done
  [ -x "$CLI" ] && timeout 5 "$CLI" --socket "$SOCKET" health >/dev/null 2>&1
}
# Whether the config is another one than `theseus init` makes: named by an option, or a second daemon's.
second_config() { [ "$CONFIG_NAMED" = 1 ] || [ "$UNIT_NAME" != theseusd ]; }

# What keeps this machine from running Theseus at all, in a sentence; nothing when it can.
machine_lacks() {
  [ "$(uname -s)" = Linux ] || { echo "Theseus runs on Linux only, and this is $(uname -s)"; return; }
  [ "$(id -u)" != 0 ] || { echo "it is set up as the person who uses it, never as root"; return; }
  [ "$(stat -fc %T /sys/fs/cgroup 2>/dev/null)" = cgroup2fs ] || {
    echo "the kernel's control groups are the old ones: it has to be started with systemd.unified_cgroup_hierarchy=1"
    return
  }
  case $(systemctl --user is-system-running 2>/dev/null) in running | degraded | starting | initializing) ;; *)
    if grep -qi microsoft /proc/sys/kernel/osrelease 2>/dev/null; then
      echo "systemd is off in WSL: put systemd=true under [boot] in /etc/wsl.conf, then run \`wsl --shutdown\` in Windows"
    else echo "no systemd of the person's own answers: it takes a login session of theirs (not su or sudo), with XDG_RUNTIME_DIR set"; fi
    return ;;
  esac
  [ $built = 1 ] && return
  # What an earlier build left counts as room: the next one goes on in it.
  local free gb had at=$TARGET
  while [ ! -d "$at" ]; do at=$(dirname "$at"); done
  had=$(du -sk "$TARGET" 2>/dev/null | cut -f1)
  free=$((($(df -Pk "$at" | awk 'NR==2 {print $4}') + ${had:-0}) / 1048576))
  gb=$(awk '/^MemTotal|^SwapTotal/ {s+=$2} END {print int(s / 1000000)}' /proc/meminfo)
  [ "$free" -ge $NEEDS_DISK ] || echo "building Theseus takes about $NEEDS_DISK GB of disk here, and there are $free"
  # A machine sold with 8 GB has a little less of it.
  [ "$gb" -ge $((NEEDS_MEMORY - 1)) ] || echo "building Theseus takes about $NEEDS_MEMORY GB of memory (swap counts), and there are $gb"
}

MODEL_LACKS=0 MODEL_DIR=""
BUILD_TAKES="20 to 30 minutes"
[ "$(nproc)" -ge 8 ] || BUILD_TAKES="longer than half an hour on $(nproc) cores"
[ ! -e "$TARGET/theseusd" ] || BUILD_TAKES="as long as a first one or much less, by how much has changed ($BUILD_TAKES)"

NAMES=() STATES=() DOES=() SAYS=() RUNS=() CHECKS=()
BLOCKED=0 # 1: something of the person's own comes before anything can be done
plan_step() { # plan_step NAME STATE DOES [SAY RUN CHECK]
  NAMES+=("$1") STATES+=("$2") DOES+=("$3") SAYS+=("${4:-}") RUNS+=("${5:-}") CHECKS+=("${6:-}")
}

# What the settings lack of the four things Theseus needs, as the build that is there says it: nothing before one is.
settings_lack() {
  [ -f "$CONFIG" ] && [ -x "$TARGET/theseusd" ] || return 0
  # Settings that no Theseus here uses are not this one's to judge, and a template that waits to be filled in has words of its own.
  [ $SETTINGS = 1 ] || return 0
  ! secrets_of "$CONFIG" | grep -q '<' || ! is_placed || return 0
  env -u OP_SERVICE_ACCOUNT_TOKEN -u THESEUS_OP_TOKEN_FILE "$TARGET/theseusd" ${TOKEN_ARGS[@]+"${TOKEN_ARGS[@]}"} --config "$CONFIG" config --lacks 2>/dev/null ||
    echo "Its settings do not load: $CONFIG"
}

make_plan() {
  local CLI cores i lacks root_line="" what="" theseus running refs
  built=1 placed=0
  [ "$BUILD" = 0 ] || is_built || built=0
  [ $built = 1 ] && is_placed && placed=1
  cores=$(nproc)
  lacks=$(machine_lacks | paste -sd';')
  if [ -n "$lacks" ]; then
    plan_step machine yours "$lacks" "Theseus can't be set up here yet: $lacks." "" "$AGAIN has this step as done"
    BLOCKED=1
  else plan_step machine done "Linux with systemd, $cores cores"; fi
  if [ $built = 0 ]; then
    # What needs root is one line, once: the packages, and linger while they are at it.
    lacks=$(build_lacks)
    if [ -n "$lacks" ]; then
      root_line=$(packages_command)
      if [ -n "$root_line" ]; then
        what="This gets what is missing, and lets Theseus go on running when you log out. It asks for your password."
        linger_on || root_line+=" && sudo loginctl enable-linger $ME"
      else what="Get them with this system's package manager: $lacks."; fi
      plan_step system yours "the build needs $NEEDS_PACKAGES; this machine lacks: $lacks" \
        "Theseus is built on this machine, and that takes a compiler and a few tools from the system's packages. $what" "$root_line" "$AGAIN has this step as done"
      BLOCKED=1
    else plan_step system done "a C and C++ compiler, make and cmake"; fi
    if rust_ok; then plan_step rust done "Rust $CHANNEL"
    else plan_step rust to_do "get Rust $CHANNEL from rust-lang.org, checked against its published sum, for this user alone (~/.cargo and ~/.rustup)"; fi
    if node_ok; then plan_step node done "Node $(node --version)"
    else plan_step node to_do "get Node $NODE_PIN from nodejs.org, checked against its published sum, for this user alone (~/.nvm): the web page is built with it"; fi
    plan_step build to_do "build Theseus from this checkout: $BUILD_TAKES, most of them silent; --apply does it in the background"
  elif [ "$BUILD" = 0 ]; then plan_step build done "left out (--no-build): the programs are those in $TARGET"
  else plan_step build done "built from this checkout"; fi
  if [ $placed = 1 ]; then plan_step programs done "theseus, theseusd and what goes with them are in $PREFIX"
  else plan_step programs to_do "put theseus, theseusd and what goes with them into $PREFIX"; fi
  MODEL_DIR=$(model_dir)
  if [ -n "$MODEL_DIR" ]; then
    if has_model; then plan_step memory done "the model memory finds things by their meaning with is in $MODEL_DIR"
    else
      MODEL_LACKS=1
      plan_step memory to_do "get the model memory finds things by their meaning with: 550 MB from huggingface.co, checked against the sum this source names, into $MODEL_DIR. Without it memory finds things by their words alone"
    fi
  fi
  running=$(systemctl --user is-active "$UNIT" 2>/dev/null)
  theseus=$(shq "$PREFIX/theseus")
  if [ -n "$KEPT" ]; then
    if [ $RESTARTS = 1 ] && [ "$running" = active ] && { [ $placed = 0 ] || runs_old; }; then
      plan_step service to_do "the service starts again on these programs, and stays as it is otherwise: $KEPT"
    else plan_step service done "the service stays as it is: $KEPT"; fi
  elif [ ! -e "$CONFIG" ] && second_config; then
    [ $placed = 0 ] || plan_step settings yours "there are no settings at $CONFIG yet" \
      "There are no settings at $CONFIG yet. This writes them from the template; then put the names of your keys into them, as the file says." \
      "scripts/setup.sh$GIVEN" "$AGAIN has this step no more"
  elif [ ! -e "$CONFIG" ]; then
    # Asked of the person once the programs are there: before, there is nothing to run.
    [ $placed = 0 ] || plan_step settings yours "Theseus has no settings yet: theseus init makes them, and starts it" \
      "Theseus is built. What is left for you is one command in your own terminal: it asks for the four things Theseus needs and only you can get (docs/setup.md, What you need), tries each, gives you a code to send your bot, and asks whether a task may start without asking you. It shows no key." \
      "$theseus init --keys" "$theseus init --plan"
  else
    lacks=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /</ { print $1 }' | paste -sd' ')
    refs=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^op:\/\// { n++ } END { print n + 0 }')
    if [ -n "$lacks" ]; then
      plan_step settings yours "$CONFIG still has the template's placeholders: $lacks" \
        "The settings at $CONFIG still have placeholders where the names of your keys belong: $lacks. Put your own there, or take out the line of a service you don't use, and with a model provider's its table under [providers] and the [profiles] that name it; Theseus needs anthropic_api_key, brave_api_key, jev_api_key and discord_bot_token." "" "$AGAIN has this step no more"
      BLOCKED=1
    elif [ $built = 1 ] && lacks=$(settings_lack) && [ -n "$lacks" ]; then
      plan_step settings yours "$(printf '%s' "$lacks" | sed '/^This asks for/,$d' | paste -sd' ' | tr -s ' ')" \
        "Your settings at $CONFIG lack something that Theseus needs and only you can give. Until then nothing is replaced, and what runs goes on as it is." \
        "$(printf '%s\n' "$lacks" | sed -n '/^This asks for/{n;s/^ *//;p;}')" "$AGAIN has this step no more"
      BLOCKED=1
    elif by_hand "$running"; then
      plan_step service yours "a Theseus that was started by hand runs, and the service can't start beside it" \
        "A Theseus that you started by hand is running. Stop it, and it can run as a service." "$(shq "$CLI") --socket $(shq "$SOCKET") shutdown" "$AGAIN has this step as to do"
      BLOCKED=1
    elif [ "$refs" != 0 ] && [ -z "$TOKEN" ]; then
      plan_step vault yours "$CONFIG names $refs things in 1Password, and no token file is named to read them with" \
        "Theseus reads its keys from 1Password with a service account's token. Put that token in a file only you can read (docs/user-service.md shows how), and tell me the file's name, not what is in it." \
        "" "scripts/setup.sh$GIVEN --op-token-file FILE --plan"
      BLOCKED=1
    elif [ $placed = 1 ] && [ "$running" = active ] && ! runs_old; then plan_step service done "Theseus runs, with $CONFIG"
    else plan_step service to_do "Theseus is started as a service of this user on these programs, with $CONFIG, now and $(linger_on && echo "with the machine" || echo "at every login; it goes on when you log out where the system lets it"), its unit written again where it differs"; fi
  fi
  # Named by all it was made from: the steps, the tree, the options, the settings, and the service's state.
  PLAN_ID=$({
    printf '%s\n' "${THESEUS_SCRATCH:-}" "$built" "$placed" "$running" "$BUILD" "$CONFIG" "$PREFIX" "$TARGET" "$UNIT" "${STATE_DIR:-${THESEUS_STATE_DIR:-}}" "$SOCKET" "$TOKEN" "$KEPT" "${NAMES[@]}" "${STATES[@]}" "${DOES[@]}"
    "$ROOT/scripts/tree-stamp.sh" 2>/dev/null
    cat "$CONFIG" "$UNIT_FILE" 2>/dev/null
  } | sha256sum | cut -c1-12)
  # Said of the first thing to do, and no part of the plan's name: it is another number of minutes at every look.
  [ "$PHASE" = 0 ] && runs_now && [ "$(cat "$RUN_DIR/of")" = "$ROOT$GIVEN" ] || return 0
  UNDER_WAY=1
  for i in "${!NAMES[@]}"; do
    [ "${STATES[$i]}" = to_do ] || continue
    DOES[i]="UNDER WAY for $(minutes "$(run_took)") by an --apply, so don't start another ($WAIT waits for its end): ${DOES[$i]}"
    break
  done
}
UNDER_WAY=0 # 1: an --apply works in the background now

plan_text() {
  local i
  for i in "${!NAMES[@]}"; do
    printf '  %-6s %s: %s\n' "${STATES[$i]/_/ }" "${NAMES[$i]}" "${DOES[$i]}"
    [ -z "${SAYS[$i]}" ] || printf '         %s\n' "${SAYS[$i]}"
    [ -z "${RUNS[$i]}" ] || printf '         run: %s\n' "${RUNS[$i]}"
    [ -z "${CHECKS[$i]}" ] || printf '         then: %s\n' "${CHECKS[$i]}"
  done
  if [ $UNDER_WAY = 1 ]; then printf 'It is being done now. This waits for its end: %s\n' "$WAIT"; return; fi
  if [ $BLOCKED = 1 ]; then printf 'Yours comes first. Then look again: %s\n' "$AGAIN"; return; fi
  case " ${STATES[*]} " in *" to_do "*) printf 'To do it: scripts/setup.sh%s --apply %s\n' "$GIVEN" "$PLAN_ID" ;; esac
}
# A text as JSON has it. A character that prints nothing (a path may hold one) is left out.
json_words() {
  local s
  s=$(printf '%s' "$1" | tr '\n\t' '  ' | tr -d '\000-\037\177')
  s=${s//\\/\\\\}
  printf '"%s"' "${s//\"/\\\"}"
}
plan_json() {
  local i sep=""
  printf '{"command": %s, "id": "%s", "steps": [' "$(json_words "scripts/setup.sh$GIVEN")" "$PLAN_ID"
  for i in "${!NAMES[@]}"; do
    printf '%s\n  {"name": "%s", "does": %s, "state": "%s"' "$sep" "${NAMES[$i]}" "$(json_words "${DOES[$i]}")" "${STATES[$i]}"
    [ -z "${SAYS[$i]}" ] || printf ', "say": %s' "$(json_words "${SAYS[$i]}")"
    [ -z "${RUNS[$i]}" ] || printf ', "run": %s' "$(json_words "${RUNS[$i]}")"
    [ -z "${CHECKS[$i]}" ] || printf ', "check": %s' "$(json_words "${CHECKS[$i]}")"
    printf '}'
    sep=,
  done
  printf '\n]}\n'
}
# What is the person's own, with the words for them.
plan_left() {
  local i
  for i in "${!NAMES[@]}"; do
    [ "${STATES[$i]}" = yours ] || continue
    printf '\nYours: %s\n' "${SAYS[$i]}"
    [ -z "${RUNS[$i]}" ] || printf '  %s\n' "${RUNS[$i]}"
  done
}

# fetched URL SUMS_URL NAME DIR: NAME in DIR, once it has the sum its makers publish for it.
fetched() {
  curl -fsSL --proto '=https' --retry 3 -o "$4/$3" "$1" && curl -fsSL --proto '=https' --retry 3 -o "$4/sums" "$2" || return 1
  [ "$(sha256sum "$4/$3" | cut -d' ' -f1)" = "$(awk -v n="$3" '$2 == n || $2 == "*" n || $2 ~ "/" n "$" {print $1; exit}' "$4/sums")" ] || {
    say "$1 does not have the sum its makers publish: not used"
    return 1
  }
}
# The model's two files, each gone on with where an earlier download was cut off.
get_model() {
  local from f sum got
  from=https://huggingface.co/nomic-ai/$(model_says name)/resolve/$(model_says revision)
  mkdir -p "$MODEL_DIR" || return 1
  for f in tokenizer.json model.safetensors; do
    case $f in tokenizer.json) sum=$(model_says tokenizer_sha256) ;; *) sum=$(model_says weights_sha256) ;; esac
    [ ! -s "$MODEL_DIR/$f" ] || continue
    say "getting $f from huggingface.co"
    curl -fsSL --proto '=https' --retry 3 --speed-limit 1000 --speed-time 60 -C - -o "$MODEL_DIR/$f.part" "$from/$f"
    got=$?
    if [ "$(sha256sum "$MODEL_DIR/$f.part" 2>/dev/null | cut -d' ' -f1)" != "$sum" ]; then
      # A part is kept for the next time, unless nothing can go on from it: a whole file that is not the one (0), a server that
      # refuses to go on (22, 33), or a disk with no room (23).
      case $got in 0 | 22 | 23 | 33) rm -f "$MODEL_DIR/$f.part" ;; esac
      [ $got != 0 ] || say "$f is not the file this source names: not used"
      return 1
    fi
    mv -f "$MODEL_DIR/$f.part" "$MODEL_DIR/$f" || return 1
  done
}
get_rust() { # get_rust DIR
  local from
  from=https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu
  if ! command -v rustup >/dev/null 2>&1; then
    say "getting rustup from rust-lang.org"
    fetched "$from/rustup-init" "$from/rustup-init.sha256" rustup-init "$1" && chmod +x "$1/rustup-init" &&
      "$1/rustup-init" -y -q --profile minimal --default-toolchain none --no-modify-path || return 1
  fi
  say "getting Rust $CHANNEL"
  # The one rust-toolchain.toml names. An older rustup has no such command, and gets it when a rustc is asked for.
  (cd "$ROOT" && { rustup toolchain install || rustc --version; }) >/dev/null
}
get_node() { # get_node DIR
  local arch=x64 name from=https://nodejs.org/dist/v$NODE_PIN to=${PINNED_NODE%/bin}
  [ "$(uname -m)" = aarch64 ] && arch=arm64
  name=node-v$NODE_PIN-linux-$arch.tar.gz
  say "getting Node $NODE_PIN from nodejs.org"
  fetched "$from/$name" "$from/SHASUMS256.txt" "$name" "$1" &&
    mkdir -p "$1/node" "${to%/*}" && tar -xzf "$1/$name" -C "$1/node" --strip-components 1 && rm -rf "$to" && mv "$1/node" "$to"
}
# The plan's rust and node steps.
get_tools() {
  local d ok=0
  rust_ok && node_ok && return 0
  d=$(mktemp -d) || return 1
  { rust_ok || get_rust "$d"; } && { node_ok || get_node "$d"; } || ok=1
  rm -rf "$d"
  use_node
  return $ok
}
