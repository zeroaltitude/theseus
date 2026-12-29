# theseusd

The daemon binary: the kernel behind the protocol, on a Unix socket (the default) or `--stdio`. Also its
subcommands: `job-wrapper`, `check`, `config`, `example-config`, `example-bindings`, `init`, `restore`, and
`install`. `init` (`src/init.rs`, issue 121; `theseus init` execs it) is the guided first setup: the four things Theseus needs
(`docs/design/needs.md`), each tried and kept before the next, secrets as references, the owner bound by a one-time code sent to the bot in a DM (`theseus_discord::pair`), files never replaced unsaid.
`example-config` prints the template, byte for byte, and `config --sparse` prints the loaded config cut to what
differs from the defaults, which loads to the same config (`theseus_core::config::sparse_note`, theseus-vwar).

Key modules: `main.rs`, `web.rs`, `install/`. Read by: (a binary).

## What's here

- `src/main.rs`: the start, in the order serve-first requires: the token, the config, secrets resolving in the
  background, the store, the kernel's startup, then serving. The network, and every fsync but the kernel's one, go
  in `after_serving`, as do the actors (the harness loop, the driver, telemetry, the web UI, Discord), which start
  as soon as the socket answers. Also the signal arms (SIGINT and SIGTERM are one clean stop) and the reaper.
- The index tender (row 51): `after_serving` starts the core's supervisor (`theseus_core::tender`) as soon as the
  socket answers, the socket daemon only, and the supervisor starts a tender 2 s later (one an exec kept is taken
  over at once); the reaper hands it each tender's exit; a stop sends the tender SIGTERM and never waits. It runs
  the `theseus-index` beside this binary, never one on PATH.
- The L1 role (M4 17b): `job-sandbox`, an L1 job's init, dispatched first in `main`, before the umask, clap, and
  tracing. Nothing probes L1 at the start: `check` runs its self-test on demand (`/bin/true` in L1 from the
  check's own process, `Sandbox::self_test`), and health reports the last real L1 launch (theseus-gyin). An L1 job
  has no cgroup, but in a jobs group (below). `tests/sandbox.rs` runs real L1 jobs, its state dir and socket inside the workspace so the view's
  hiding is what keeps them out.
- **Socket activation and `sd_notify`** (theseus-r8yj, `src/systemd.rs`): both units are `Type=notify`
  with `NotifyAccess=main`, so `systemctl start theseusd` returns when the daemon can **answer**, not when
  the process exists. `Systemd::from_env` reads the five variables (`LISTEN_PID`, `LISTEN_FDS`,
  `LISTEN_FDNAMES`, `NOTIFY_SOCKET`, `WATCHDOG_USEC`) once, in `main`, before the runtime and before any
  child, and removes all five, so no job inherits them and none can take the daemon's listener. `READY=1`
  is said in `serve_socket` once the listener is up (and in the `--stdio` arm once its one connection is
  being served), `STOPPING=1` at a clean stop but **never** at a restart in place, whose pid lives on
  through the exec. systemd takes no `STOPPING=1` back: it kills what is still there at `TimeoutStopSec=`, READY or
  not. A restart rings the `shutdown` wake too, so `select!` may take either arm: what was asked for is read once, in
  `src/ending.rs` (`Ended`), the only caller of `stopping`, and everything after the loop goes by that. SIGINT and
  SIGTERM are a stop during a restart as well, found right before the exec if the loop was over (`ending::signalled`).
  `config_copy.rs` holds both, with a stand-in for systemd's socket; `THESEUS_TEST_RESTART_ARM_LAST` and
  `THESEUS_TEST_EXEC_HOLD` are its plants. A socket systemd passed on fd 3 is adopted instead of bound (`activated` in the
  `socket` startup phase) and its path is not unlinked at the stop: the socket unit owns it. `WATCHDOG=1`
  goes at half of systemd's own `WATCHDOG_USEC`, and **no unit this binary installs sets `WatchdogSec=`**,
  so a watchdog is the operator's own drop-in, never a default. Known limit: a restart in place (the
  vault's changed note) does not carry the passed socket — the variables are gone and fd 3 is
  close-on-exec — so the new image binds `[server] socket` instead. `tests/systemd.rs` runs the real
  binary: READY then an immediate `health` with no retry, the ping, the stop, and a socket the test bound
  and passed as fd 3.
- The units ask for `Delegate=yes` (theseus-a5nv): the daemon stays in its unit's cgroup, readied after serving
  (`theseus_core::cgroup`), and each L0 job's command is born in a threaded cgroup of its own below it. A restart
  while a job runs starts as any start does, so there is no stop hook. `tests/cgroup.rs` proves the stop, the cap,
  and the restart in delegated scopes and units, and skips where there is no user systemd. With `DelegateSubgroup=daemon`
  (systemd 254; build 313, `docs/user-service.md`) the daemon is in a leaf and all jobs in `<unit>/jobs` under
  `[tools] jobs_memory_percent`. **The line goes in or out only with the unit's cgroup empty**: one old process there
  and systemd cannot start the daemon (219/CGROUP). No unit `theseusd install` writes has it, for that reason.
- `hand` (step 40, theseus-mgw.6): a hand, the job wrapper inside AWS, run in the hand image (`infra/aws/hand/`) as
  Lambda's bootstrap or a Fargate task's command, never by hand. It reads no config, store, or secret: its spec (in
  the Lambda event, or `THESEUS_HAND`) is its whole input. Its code is `theseus_core::aws::hands::hand`.
- The MCP server's L1 role (M7 43a): `mcp-sandbox`, dispatched second in `main`, after `job-sandbox` and before
  anything else, so it spawns the server's init from its main thread (`theseus_kernel::mcp_l1`). The board spawns it
  as an ordinary stdio child. `tests/mcp_l1.rs` runs a real server in L1 (as root, only L1's refusal; run it as an
  ordinary user, uid 65534 under `setpriv` on a root-only machine). `theseus-sim fake-mcp` ends when its stdin does,
  so a kill test needs `--outlive-stdin` to see the role's watch of the daemon (theseus-grxh).
- `job-wrapper` catches SIGTERM from its first moments (M4 18a): a cancel asks it alone, and it stops its job's
  whole tree (`theseus_kernel::tree`), an L1 job through its init, then answers in the spool.
  `tests/job_wrapper.rs` stops real trees, a `setsid` sleeper included; `tests/sandbox.rs` an L1 job's.
- `--one-shot SECS` (with `--stdio`, theseus-mqxk): `theseus --spawn ask` says the daemon serves one run, which
  it follows for at most SECS after its turn; set on the core before serving (`one_shot.rs`). `tests/spawn_follow.rs`
  runs the follow through the real CLI; `tests/continuations.rs` holds the socket daemon unchanged.
- **Connections** (theseus-7vtp): `serve_socket` raises the soft `RLIMIT_NOFILE` toward the hard one before it serves
  (`theseus_core::conns`, at most `SOFT_TARGET`, 65,536, since jobs and terminals inherit it; both numbers logged at
  info), holds socket connections to `[server] max_connections` (0: the limit less 256, at most 8192) by one counter,
  and tells one past it a protocol error (`-32007`, "the daemon holds N connections, its ceiling; close one and
  retry") before it closes it. An accept error is logged (one line a
  second, with a count) and waited 50 ms, never returned: nothing in the loop ends the daemon but a stop. A debug
  build's `THESEUS_TEST_ACCEPT_ERRORS=N` fails the first N accepts. The other accept loops: the web UI's is axum's
  (it logs and sleeps 1 s on an error), the harness's notify socket takes the same rule, and the egress proxy's
  waits out EMFILE and its kin. The units carry `LimitNOFILE=65536`, `TasksMax=49152` and `MALLOC_ARENA_MAX=2` (freed memory the allocator could not give back: 87 MiB held after work and a trim by default, 44 with two arenas; `install/tests_arena.rs`). `tests/connections.rs`;
  `scripts/conn-watchers.py` is the live check (watchers past 1,100).
- `src/web.rs`: the web server for the cockpit, at `/`. It embeds `cockpit/dist` (with `allow_missing`) as the one brotli copy the cockpit's build writes beside
  each file (`cockpit/compress.ts`; fonts raw), and `web/encoded.rs` serves it by `Accept-Encoding` (brotli when taken, else
  the copy decoded, a gzip client too; `Vary`, and the file's own `Content-Type`; no `Range`, as ever). A dist from before the copies
  fails `every_embedded_asset_decodes_to_its_dist_file`, naming its first file. It redirects
  the cockpit's old `/cockpit/…` to the same route at `/…`, and refuses a wrong `Host` or `Origin` and any uid but
  the daemon's own.
- `src/install/`: `theseusd install`, the daemon as a systemd service (`--user`, or `--separate` as root). It prints
  a plan and changes nothing; `--apply` performs it, `--check` compares, and `--remove` is the inverse. A `--user` unit's
  token file is checked by `stat` alone and never opened (`token.rs`): a regular file, the operator's, mode 0600 or
  stricter, not empty, else the plan refuses and says the fix, and so does `--apply`, before it writes anything.
  `--op-token-file` is a global flag, so it works before the subcommand and after it; the plan's hint is the command as
  typed with it added. `--apply` with no token file named refuses unless `--token-from-drop-in` says a drop-in supplies
  it (a plan only notes it). Both units restart after 1 s and stop a crash loop at 10 starts in 300 s
  (`StartLimit*`). `--user --unit NAME` writes a second daemon's unit, `NAME.service`, whose description and
  drop-in hint name it; the default unit's text is as it always was, so an installed unit still matches its plan.
  `scripts/user-service.sh` wraps all of this (`docs/user-service.md`), and `scripts/setup.sh` wraps that.
- The config's source (theseus-5aqz): `--config`, else `THESEUS_CONFIG`, else `~/.theseus/theseus.toml` if it exists,
  else `/etc/theseus/theseus.toml` (`theseus_core::config::find_config`), found once in `main` before `install`'s
  dispatch, so a plan writes the file the lookup found into the unit. `config` and `check` name the source and how it
  was found; neither file is `NO_CONFIG`. A debug build's `THESEUS_TEST_SYSTEM_CONFIG` stands in for
  `/etc/theseus/theseus.toml`, so a test never reads the machine's: set it in any test that runs `theseusd` without
  `--config` (`tests/default_config.rs`).
- `cockpit/dist/`: the cockpit's build, ignored. In a debug build it is read as it is served, so the suite's tests of
  `/` see the build the gate made before them.

## Invariants

- **Serve first.** Nothing on the start path waits for a secret, the network, or a model, and no new work joins it
  without its bench row (`theseus-sim bench lifecycle`).
- **A config in the vault** starts from its last-known-good copy, and acts on it at once when its sha256 is the one
  the daemon recorded in the store as it wrote it (theseus-zmgb); an edited copy makes the start exec itself to read
  the vault first. After serving, the vault is read once, and a changed note restarts the daemon in place: an exec
  of `/proc/self/exe`, with the same pid.
- **Pending settings recovery** (`src/change_back.rs`, core `config_change/restart.rs`): an unreadable marker in the selected state directory refuses startup, never means no operation. An interrupted plain restart refuses a second start and never restores a settings file: it changed no settings. Receipt discovery still uses the explicit state directory, or the directory named by the configuration; staged state-directory redirection is not covered by this guard. `tests/plain_restart_recovery.rs` holds the refusal paths.
- **Every clean stop is one path**: the `shutdown` method, SIGINT, SIGTERM, and a restart onto a changed note. Each
  writes `server.stopping` and checkpoints, so the next start replays nothing. The store's close takes the stop's
  last checkpoint again, so a record a task the stop never waited for writes after it is not replayed either: the
  driver's `driver.started` row did, when a stop came as the daemon began to serve (theseus-fts6). The stop's
  answer is written before the daemon stops.
- **The log never blocks the daemon** (`src/logq.rs`): a serving daemon (the socket or `--stdio`) hands each log
  line, whole, to a queue of at most 8,192 lines and 8 MiB that one thread (`log-writer`) writes to stderr in order.
  Full, it drops the new line and, once caught up, says how many in one line. It is flushed, each wait bounded, at a
  clean stop, before a restart's exec, before a failed start's error, and first in the panic hook. The record (the
  ledger, the store) never goes through it; the commands that run and end write stderr themselves. A debug build's
  `THESEUS_TEST_LOG_HOLD` and `THESEUS_TEST_WAL_HOLD` name a FIFO that holds the log's or the store's writer inside
  its write (`theseus_store::hold_by_fifo`), for `tests/log_holds.rs`; a release build has neither. What writes
  stderr directly in a serving daemon: the panic path (the crash file's warning, the panic's own message), which
  runs after the queue's flush, and the error that ends a start, printed after it; the index tender and any child
  that inherits stderr are other processes, so their lines are not ordered against the queue's.
- **A position read on a worker waits off it** (`Wal::last_position_off_worker`): `Store::last_position` is a locked
  read that decides what the kernel stages; when the writer holds the lock across a write it is waited for inside
  `blocking`, which hands the worker's role to another thread first (tokio's blocking pool, 512 threads at most, one
  per caller that waits at once), so a stalled disk holds the callers that need the position and not the daemon.
  `tests/log_holds.rs` holds both writers on one worker and reads `health` and another session meanwhile.
- **A serving daemon is a child subreaper** (`children::adopt`): a job's orphans are its to adopt and reap.
- **One index tender per state dir**, and none outlives its daemon: it holds `<state>/index/LOCK`, exits when the
  daemon's pid does (`--parent`), and after a restart in place the new image takes it over (`children::relearn`
  knows it by its command line). A test config from the template turns `[index]` off (`common::safe_note`): a
  tender would read the operator's model files. `tests/tender.rs` turns it on, with the real binary.
- **Files are the operator's alone**: umask 077 before anything is created, and the state dir, store, and spool
  0700. A job's command gets the operator's own umask back.
- **A panic writes a crash file, then aborts** (`panic = "abort"`, Review 2's consideration 1). `daemon()` installs
  the hook once the state dir exists; it writes `crash-<mode>.json` beside the store. `after_serving` takes it into
  `crashes/`, logs it, writes `server.crashed`, and health reports the newest. A debug build panics there when
  `THESEUS_TEST_PANIC=after_serving` (`crash::planted`), for `tests/crash.rs`; a release build has no plant.
- **Code that runs as root** (`install --separate`): every deletion is one planned file, an empty directory, or a
  socket, never recursive; ownership changes use `lchown`; account tools run by absolute path; `userdel` never
  takes the state dir.

## Tests

- `tests/*.rs` run the real binary. `tests/common/mod.rs` has `Daemon`, which kills and reaps its process when
  dropped: use it for every spawned daemon (an explicit stop alone once leaked one for 45 minutes).
- `tests/whole_replay.rs` runs an L1 check in the daemon's own process: unprivileged (uid 65534 under `setpriv` on a
  root-only machine) it checks the check ran; as root, only L1's refusal. A debug build's
  `THESEUS_TEST_L1_WAIT_DELAY_MS` holds the wait's next look at its init (`job_l1`), so the sweep comes first as it
  does on a loaded machine (theseus-1b2zm).
- `tests/common/model.rs` is a stand-in Messages API: tool calls per prompt, and `FakeModel::requests()` keeps
  every request, so a test reads which model each turn asked for.
- `tests/postmortem_incident.rs` (theseus-m2tiu) scripts an incident on a real daemon (a task with a 33 s command, a
  failing tool, a question answered and one left to expire, a `kill -9` mid-turn and the restart, a wake that comes due
  while it is down), asks the real `theseus postmortem` for the report, and, with `THESEUS_RECORD_POSTMORTEM=<dir>`
  set (it takes about 40 s, so it runs only then), writes the incident's ledger rows there as the fixture
  `crates/theseus/tests/fixtures/postmortem/incident.jsonl`. A real incident: `theseus postmortem --since 6h
  --rows-out incident.jsonl`, then read the file for names and paths before it is committed.
- `tests/acceptance_journey.rs` (theseus-ypnxt.8, theseus-h9tu1) is the cross-surface journey on one daemon: the DM and
  the CLI start two tasks; both appear (`theseus tasks`, a forum post and card, the pinned board, presence); each asks and
  the question is on its Discord card and in `theseus tasks`; one is answered from the CLI and the other by a Discord press,
  and each clears on the other surface; the owner joins a working task from its post, pauses it with the reaction and resumes
  it; both report to the DM; `theseus digest` lists them. It counts the rings (only a question, a failure or a finish rings
  among the task paths; the board, cards and pointers are created silent), a plain turn's frames, and each change's delay to a
  watching client. The model is `theseus-sim fake-model` as a child (build `-p theseus-sim` first), Discord the in-process
  stand-in. A working window is a job waiting at a gate file the test opens, never a timer. The steps another row builds are
  ignored tests that assert that row's contract. Every time bound is held in proportion to how slowly the machine gives a thread its turn (`theseus_sim::Busy`, at most 10 times; exact on a quiet machine); `THESEUS_JOURNEY_SLOWDOWN=k` sets that factor and
  `THESEUS_JOURNEY_REPORT=file` writes the measurements as JSON (`scripts/acceptance/journey.sh` reads it). The herdr steps are
  the script's.
- `tests/user_service_script.rs` runs `scripts/user-service.sh` and the real `theseusd install --user` against stand-in
  `systemctl`, `loginctl`, `journalctl`, `theseus`, and `op` in a scratch `HOME` (the config tests also stand in for
  `theseusd`'s plan). It touches no real unit or daemon.
- The rigs that need a job's real environment (`job_approval.rs`, `reaping.rs`, `broker.rs`) use a fake `op` and a
  file config, never real secrets.

## Traps

- **A value the core keeps must not hold the core.** Anything stored in `Core` (a closure, a handle, a board's reader)
  that reaches an `Arc<Core>` again is a cycle: the core and its store outlive the runtime, redb never closes, and
  the next start repairs the whole index (install #29: the MCP server's health closure held the server, which held
  the core; only the `shutdown` method's wake broke it, so a SIGTERM leaked 9 store handles and the serving start
  went from 1 s to 8.5 s). Hold the other end by `Weak`. `tests/store_close.rs` stops a daemon with every service on,
  by `shutdown` and by SIGTERM, and fails on `outlived the runtime` in the log or a repair at the next start; the
  warning now names `core=` (live `Arc<Core>`s) and the threads left.

- A test script's wait loop must end when its temp dir is gone, or a failing test leaves it looping on a deleted
  file.
- A daemon test's CLI answer is read from `/proc` (theseus-5rvss): with no controlling terminal, or under a program
  `[policy] agent_processes` lists, it is an agent's, labelled `agent:<name>`, and a spend limit's or an AWS question's
  answer from it is refused. A test that answers as the owner gives the CLI a pty (`tests/agent_answers.rs`' `os.forkpty`
  stand-in) and lists a program of its own (`example-agent`), so where the tests run decides nothing; one that needs an
  agent's runs `setsid`.
- A `--stdio` daemon's pipes are copied by two plain threads to and from a socket pair (`src/stdio.rs`,
  theseus-xbtr), never read by tokio's stdin: that read sits on the runtime's blocking pool until the client closes
  its end, so the runtime could only be shut down with a bound, and a task still holding the core past it left the
  store open as the process ended (redb unclosed, the stop's last checkpoint lost, the whole run replayed). The
  runtime's drop now waits for its tasks in both modes, and before a restart in place's exec too, which then waits
  up to 500 ms for the stdout thread as a stop does, so no line is cut at the exec (theseus-jo7f). The stdio arm
  registers the `shutdown` method's wake before serving, as `serve_socket` does: `notify_waiters` wakes only the
  waiters registered when it is called (theseus-yg1y). `THESEUS_TEST_HOLD_CORE_MS` (a debug build's plant, in both
  modes) holds the core past a stop's start, for `tests/versions.rs` and `tests/config_copy.rs`, and
  `THESEUS_TEST_LATE_WRITE` (another) writes one record after the stop's last checkpoint (theseus-fts6), and
  `THESEUS_TEST_HOLD_CORE_THREAD_MS` holds the core on a thread of the daemon's own, which the runtime's drop does not wait for
  (`stdio::planted_thread_hold`): the stop waits for the store's close after the drop (`leak::wait_closed`, 2 s), so a thread
  mid-unit at exit leaves no handle behind (theseus-q0re4; `stop_checkpoint.rs`). The tests'
  `--stdio` client is `tests/common/stdio.rs`, each answer awaited with a bound.
- A stop or a restart that comes as the daemon begins to serve meets after_serving's startup work. A test that
  checks what the next start replays holds the stop until the daemon has settled: `config_copy.rs` holds the fake
  vault's read (`hold-read`) until `settled`, and never past half of `op`'s `OP_TIMEOUT` (10 s), after which the
  daemon gives up on the read and no restart comes (theseus-fts6). `settled` leaves out the history check, which
  waits out a busy machine.
- A wrapper's stop SIGTERMs every process it meets in its job's tree through the grace, one born after the first
  signal too, so a test job's SIGTERM trap must not fork for what it records: `stops.rs`'s took its time with
  `date`, which the wrapper's next look SIGTERMed, and left the file empty (theseus-y0lm). Take it in the shell
  (bash's `$EPOCHREALTIME`), and ignore SIGTERM before anything the trap forks.
- A start right after a stop waits up to 3 s for the store's lock. A check that reads the store's files waits for
  the old process to exit first.
