# shellcheck shell=bash
# scripts/setup.sh's plan (issue 168), read by it: what this machine has, what the setup would do, and what is the person's own. The
# steps are `theseus_protocol::setup`'s (SETUPS there lists their names), as every setup of Theseus prints them, written by hand here
# because nothing is built yet: a test reads the JSON back as that type. Reading this file does nothing; setup.sh calls what is in it.

NEEDS_DISK=20  # GB, for the build beside the checkout
NEEDS_MEMORY=8 # GB, swap counted: the link of theseusd
AGAIN="scripts/setup.sh --plan"

# What the build needs: the pinned Rust, and Node 22 or later. A pinned Node that a setup put in ~/.nvm counts, PATH or not.
CHANNEL=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml" | head -n 1)
NODE_PIN=$(sed -n 's/^pub const NODE_PIN: &str = "\(.*\)";/\1/p' "$ROOT/crates/theseus-core/src/sandbox/self_build.rs")
PINNED_NODE=$HOME/.nvm/versions/node/v$NODE_PIN/bin
rust_ok() { rustup toolchain list 2>/dev/null | grep -q "^$CHANNEL-"; }
node_ok() {
  local v
  v=$(node --version 2>/dev/null) && command -v npm >/dev/null 2>&1 && v=${v#v} && [ "${v%%.*}" -ge 22 ] 2>/dev/null
}
use_node() { node_ok || ! [ -x "$PINNED_NODE/node" ] || export PATH="$PINNED_NODE:$PATH"; }

# The system's packages the build needs and this machine lacks: their commands, then the one command that gets them.
build_lacks() {
  local c out=""
  for c in cc c++ make cmake; do command -v $c >/dev/null 2>&1 || out+=" $c"; done
  printf '%s' "${out# }"
}
packages_command() {
  if command -v apt-get >/dev/null 2>&1; then echo "sudo apt-get update && sudo apt-get install -y build-essential cmake"
  elif command -v dnf >/dev/null 2>&1; then echo "sudo dnf install -y gcc gcc-c++ make cmake"
  elif command -v pacman >/dev/null 2>&1; then echo "sudo pacman -S --needed base-devel cmake"
  elif command -v zypper >/dev/null 2>&1; then echo "sudo zypper install -y gcc gcc-c++ make cmake"
  fi
}
linger_on() { [ "$(loginctl show-user "$ME" --property=Linger --value 2>/dev/null)" = yes ]; }

# Whether the target dir's release build is of this very tree, by the proof build.sh leaves beside it: the commit, what is changed
# beside it, and theseusd's size.
is_built() {
  local b
  for b in "${SHIPPED[@]}"; do [ -x "$TARGET/$b" ] || return 1; done
  [ "$("$ROOT/scripts/tree-stamp.sh" 2>/dev/null) $(stat -c %s "$TARGET/theseusd")" = "$(cat "$TARGET/.theseus-build-stamp" 2>/dev/null)" ]
}
is_placed() {
  local b
  for b in "${INSTALLED[@]}" "$BROKER"; do cmp -s "$TARGET/$b" "$PREFIX/$b" || return 1; done
}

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
  local free gb
  free=$(($(df -Pk "$ROOT" | awk 'NR==2 {print $4}') / 1048576))
  gb=$(awk '/^MemTotal|^SwapTotal/ {s+=$2} END {print int(s / 1000000)}' /proc/meminfo)
  [ "$free" -ge $NEEDS_DISK ] || echo "building Theseus takes about $NEEDS_DISK GB of disk here, and there are $free"
  [ "$gb" -ge $NEEDS_MEMORY ] || echo "building Theseus takes about $NEEDS_MEMORY GB of memory (swap counts), and there are $gb"
}

NAMES=() STATES=() DOES=() SAYS=() RUNS=() CHECKS=()
BLOCKED=0 # 1: something of the person's own comes before anything can be done
plan_step() { # plan_step NAME STATE DOES [SAY RUN CHECK]
  NAMES+=("$1") STATES+=("$2") DOES+=("$3") SAYS+=("${4:-}") RUNS+=("${5:-}") CHECKS+=("${6:-}")
}

make_plan() {
  local cores minutes lacks root_line="" what="" theseus running refs
  built=1 placed=0
  [ "$BUILD" = 0 ] || is_built || built=0
  [ $built = 1 ] && is_placed && placed=1
  cores=$(nproc) minutes=$((10 + 120 / cores))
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
        what="This gets them, and lets Theseus go on running when you log out. It asks for your password."
        linger_on || root_line+=" && sudo loginctl enable-linger $ME"
      else what="Install a C and C++ compiler, make and cmake with this system's package manager."; fi
      plan_step system yours "the build needs a C and C++ compiler, make and cmake, and this machine lacks: $lacks" \
        "Theseus is built on this machine, and that takes a compiler and cmake from the system's packages. $what" "$root_line" "$AGAIN has this step as done"
      BLOCKED=1
    else plan_step system done "a C and C++ compiler, make and cmake"; fi
    if rust_ok; then plan_step rust done "Rust $CHANNEL"
    else plan_step rust to_do "get Rust $CHANNEL from rust-lang.org, checked against its published sum, for this user alone (~/.cargo and ~/.rustup)"; fi
    if node_ok; then plan_step node done "Node $(node --version)"
    else plan_step node to_do "get Node $NODE_PIN from nodejs.org, checked against its published sum, for this user alone (~/.nvm): the web page is built with it"; fi
    plan_step build to_do "build Theseus from this checkout: about $minutes minutes on this machine, so start it in the background with its output in a file"
  else plan_step build done "built from this checkout"; fi
  if [ $placed = 1 ]; then plan_step programs done "theseus, theseusd and what goes with them are in $PREFIX"
  else plan_step programs to_do "put theseus, theseusd and what goes with them into $PREFIX"; fi
  running=$(systemctl --user is-active "$UNIT" 2>/dev/null)
  theseus=$(shq "$PREFIX/theseus")
  if [ ! -e "$CONFIG" ]; then
    # Asked of the person once the programs are there: before, there is nothing to run.
    [ $placed = 0 ] || plan_step settings yours "Theseus has no settings yet: theseus init makes them, and starts it" \
      "Theseus is built. What is left for you is one command in your own terminal: it asks for the model's key and, if you want Discord, for your bot's token, and shows nothing of either." \
      "$theseus init --keys" "$theseus init --plan"
  else
    refs=$(secrets_of "$CONFIG" | awk -F '\t' '$2 ~ /^op:\/\// { n++ } END { print n + 0 }')
    if [ "$refs" != 0 ] && [ -z "$TOKEN" ]; then
      plan_step vault yours "$CONFIG names $refs things in 1Password, and no token file is named to read them with" \
        "Theseus reads its keys from 1Password with a service account's token. Put that token in a file only you can read (docs/user-service.md shows how), and tell me the file's name, not what is in it." \
        "" "scripts/setup.sh --plan --op-token-file FILE"
      BLOCKED=1
    elif [ $placed = 1 ] && [ "$running" = active ]; then plan_step service done "Theseus runs, with $CONFIG"
    else plan_step service to_do "Theseus is started on these programs, with $CONFIG"; fi
  fi
  # Named by all it was made from: the steps, the tree, the options, the settings, and the service's state.
  PLAN_ID=$({
    printf '%s\n' "$built" "$placed" "$running" "$BUILD" "$CONFIG" "$PREFIX" "$TARGET" "$UNIT" "$STATE_DIR" "$SOCKET" "$TOKEN" "${NAMES[@]}" "${STATES[@]}" "${DOES[@]}"
    "$ROOT/scripts/tree-stamp.sh" 2>/dev/null
    cat "$CONFIG" "$UNIT_FILE" 2>/dev/null
  } | sha256sum | cut -c1-12)
}

plan_text() {
  local i
  for i in "${!NAMES[@]}"; do
    printf '  %-6s %s: %s\n' "${STATES[$i]/_/ }" "${NAMES[$i]}" "${DOES[$i]}"
    [ -z "${SAYS[$i]}" ] || printf '         %s\n' "${SAYS[$i]}"
    [ -z "${RUNS[$i]}" ] || printf '         run: %s\n' "${RUNS[$i]}"
    [ -z "${CHECKS[$i]}" ] || printf '         then: %s\n' "${CHECKS[$i]}"
  done
  case " ${STATES[*]} " in *" to_do "*) printf 'To do it: scripts/setup.sh --apply %s\n' "$PLAN_ID" ;; esac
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
  printf '{"command": "scripts/setup.sh", "id": "%s", "steps": [' "$PLAN_ID"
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
get_rust() { # get_rust DIR
  local from
  from=https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu
  if ! command -v rustup >/dev/null 2>&1; then
    say "getting rustup from rust-lang.org"
    fetched "$from/rustup-init" "$from/rustup-init.sha256" rustup-init "$1" && chmod +x "$1/rustup-init" &&
      "$1/rustup-init" -y -q --profile minimal --default-toolchain none --no-modify-path || return 1
  fi
  say "getting Rust $CHANNEL"
  (cd "$ROOT" && rustup toolchain install) >/dev/null
}
get_node() { # get_node DIR
  local arch=x64 name from=https://nodejs.org/dist/v$NODE_PIN to=${PINNED_NODE%/bin}
  [ "$(uname -m)" = aarch64 ] && arch=arm64
  name=node-v$NODE_PIN-linux-$arch.tar.gz
  say "getting Node $NODE_PIN from nodejs.org"
  fetched "$from/$name" "$from/SHASUMS256.txt" "$name" "$1" && mkdir -p "$to" && tar -xzf "$1/$name" -C "$to" --strip-components 1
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
