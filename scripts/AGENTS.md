# scripts

The gate, its helpers, and what builds, installs and checks a daemon. Each script's header says what it does and how to call it. A
paragraph about one script goes there; about a busy machine in `GATE.md`; about releases, the service, the smokes and this host's traps
in `RELEASES.md`.

- `gate.sh`: the commit gate. `routine-test.sh`: targeted tests. `ci/`: the same gate in pieces for GitHub's runners (guarded).
- `build.sh`: the one way to build a release or an install. `setup.sh`, `user-service.sh`: from a checkout to a running service.
- `keel-guard.py`, `keel-signers`, `keel-ack.sh`: the keel. `scrub-added.sh`: what a branch adds, before it becomes public.
- `shape.sh`, `long-files.txt`, `line-pressure.py`, `invariant-pressure.py`: the shape budget and the room left in it.
- `context-ceiling.py`, `context-files.txt`: no instruction file past what a session is given of it.
- `load-rig.py`: load for a measurement that cannot outlive its caller. Never an inline busy loop.
- `stats.py` writes `STATS.md`, which a branch never touches: a landing recounts it. `status-page.py` holds `docs/status.md`'s first line.
- `openclaw-export.py`, `notes-export.py`, `rows-export.py`: imports' exporters; read only.

`gate.sh` is a shared file: it changes only at a land, one change at a time.

## The gate

It runs once, on the tree that lands, and is chained with `&&`: a `;` once let an unformatted commit through.

```bash
scripts/gate.sh && git commit -S -F <message file>       # THESEUS_GATE_NO_BENCH=1 leaves the timing benches out
```

- **Never wrap it in `flock` or `theseus-quiet.sh`**: it takes the machine's lock itself, and would wait for its own caller.
- **The order**: the door and the keel guard; every compile, without the lock (fmt, shape, features, clippy, the cockpit, the test
  build); with the lock, the registry test, the generated TypeScript, the benches, and the suite last; then `cargo deny` offline.
- **Read the clause after `gate: ok`**: it names what the run did not do, and a green with five things skipped is another green.
- **The budgets never move to make it pass** (`docs/working-agreement.md` §9).
- **A new phase that reads a command's output needs its stand-in in `test_gate_tree.py`.**

### A tree that moves under the gate

- **Never edit, check out, reset or build in a tree a gate runs in**: it compiles one tree and tests whatever is there, and four red
  tests once were nobody's. It aborts with status 75 when it sees the move, which is no verdict.
- `THESEUS_GOLDEN=write` or a stale `Cargo.lock` under the gate is a moved tree too.
- `CARGO_INCREMENTAL=0` holds for the whole gate. Flipping it half way builds everything a second time.

### The keel guard

- `keel-guard.py` prints each finding as `path:line: rule: old -> new`; its header names every rule and every watched file. Judge at the
  branch's own base: `--base $(git merge-base origin/main HEAD)`.
- **"Not a guarded file" does not mean "no ack"**: a raised number in an ordinary file is a finding too.
- **The ack** is a commit in the range, signed by a signer's key that `keel-signers` lists at the base, with `Keel: <rule> <path> — <why>` in
  the message's last paragraph, beside the `Co-Authored-By` trailer. In an earlier paragraph it counts for nothing.
- **Never run what reaches the owner's key in a test**: an unexpected prompt on his screen is the alarm.
- **Tests are named, not judged**: the reviewer answers for each that was removed or changed.
- **The door**: when this tree's `gate.sh` is not main's, main's copy judges the tree first, or a branch would be judged by the gate it
  weakened. A caller that sets `THESEUS_KEEL_BASE=HEAD` switches that question off and owes both halves itself.

### The scrub

- It reads what a branch adds and its commit messages; `scrub-added.sh <base>` must exit 0, and its output is read, not only the code.
- **Never put a real name in a test** of it, or anywhere else.

### The shape budget

- **Functions**: clippy's `too_many_lines` (100) and `cognitive_complexity` (25). An `#[expect]` whose function got shorter fails the gate until
  it is deleted: the list only shrinks. Split a new one.
- **Files**: a Rust file over 2,500 lines fails unless `long-files.txt` lists it with a ceiling and a reason. One at or under 2,500 loses its entry
  in the same commit.
- **A file that outgrows its ceiling takes its new lines in a sibling module.** Where that truly cannot be, one commit grows the file and
  writes the entry, with the owner's `ceiling-raised` ack; growing first and listing later fails both times.
- After a rebase of the marks, or a lower threshold, `shape-expect.py` rewrites them from clippy's JSON.

### Features

The shipped binaries get no fewer features built alone than in the workspace, or the gate tests a program nobody installs. When the
`features` phase fails, name the feature in the crate that needs it, or drop it from the crate outside the shipped ones (`RELEASES.md`, "Releases").

### The daily deny job

The gate judges the tree against the advisory database as it stands, and only the owner's `cargo deny fetch db` moves that one, so main is never
red tomorrow with no commit in between. `deny-daily.sh` fetches into a database of its own and says what is new.
A red `cargo deny` on an untouched tree means the pin moved: ignore each id in `deny.toml` with its reason, or take the fix.

It is not installed. To schedule it once, as the operator's user:

```ini
# ~/.config/systemd/user/theseus-deny.service
[Unit]
Description=Theseus: the daily cargo deny check (theseus-goa8)
[Service]
Type=oneshot
Nice=19
IOSchedulingClass=idle
ExecStart=%h/projects/theseus/scripts/deny-daily.sh

# ~/.config/systemd/user/theseus-deny.timer
[Unit]
Description=Theseus: the daily cargo deny check
[Timer]
OnCalendar=*-*-* 05:15:00
Persistent=true
RandomizedDelaySec=15m
[Install]
WantedBy=timers.target
```

then `systemctl --user daemon-reload && systemctl --user enable --now theseus-deny.timer`.

### The flaky list

- **Onto it**: a test that fails under load by construction, with an issue that fixes it: one override in `.config/nextest.toml` for the one
  test, `retries = 2`, the issue in a comment. Never a blanket retry: it hides a real race.
- **Off it**: in the commit that fixes the test, proven by a forced order or a planted revert. A rate only corroborates: a test that fails one
  time in ten passes five of five more often than not.
- **A wrong answer is never a flake**, whatever the load. A timeout under load is another thing.
- A test that measures a small time goes in the `timing` group, which runs its members one at a time, and retries nothing.

## setup.sh

`docs/setup.md` is its how-to. What to keep true:

- **`--dry-run` runs nothing but reads**: no `theseusd`, no socket, since the default one is the operator's daemon.
- **It never writes a secret, never overwrites a config**, and shows a key that differs, never its value.
- **The steps are `theseus_protocol::setup::SETUPS`'s**: a new one goes there first.
- **An installed service is read first** (`unit_flag`), and an update goes on with its config, state dir, socket and token file.
- **Running it twice changes nothing the second time.** Exit status 3 is a stop for the operator, not a failure.
- **Prove it with a scratch run only**: `--prefix`, `--config`, `--state-dir`, `--socket` and `--unit theseus-scratch-<name>`, never the defaults on
  this machine.
