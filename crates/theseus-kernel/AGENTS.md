# theseus-kernel

The durable kernel (spec §3.2a, §3.15, §3.16): every state transition of executions and actions, written as WAL frames through
the `Store` contract. Synchronous and deterministic. Read by theseus-core, theseus-discord, theseusd and theseus-sim.

Key modules: `kernel.rs` and `kernel/` (the transitions), `tx.rs`, `locks.rs`, `types.rs`, `outbox.rs`, `children.rs`; a job's are
`job.rs`, `job_wait.rs`, `job_linger.rs`, `tree.rs`, `cgroup.rs`, `spawn.rs`, `mask.rs`, `job_l1.rs`; money's `overdraw.rs`,
`day_ceiling.rs`, `spend_window.rs`, `task_limit.rs`; time's `cron.rs`, `routines.rs`.

## Transitions

- **One frame per mutating method, or per transaction**: the records that change, and the ledger rows that describe them. A
  crash between two frames must leave a state some call produced.
- **Several transitions in one frame are a transaction** (`Kernel::frame`), never a new combined transition.
- **A transition holds its execution's lock from the read until its frame is indexed.** Taking a lock this thread holds, one a
  transaction did not name, or one beside any other panics: name every execution at the start.
- **No kernel transition takes a session's lock.** The order is the session, then the execution.
- **Time is injected** (`Clock`). The kernel never reads the wall clock, or the simulator proves nothing.
- **A new transition belongs in `theseus-sim kernel-sim`'s random operations**, with the invariant it must keep.
- **Read by state** (`executions_by`, `actions_by`, `terms.rs`), never every record, on a path that runs often.

## Stops and outcomes

- **A stop is not a cancel.** A cancel is terminal and settles what was never dispatched in its own frame; a stop halts the work
  and keeps the conversation; `stop_call` ends one call.
- **An attempt that may have run is `OutcomeUnknown`**, its money held, or booked when its process is gone.
- **A cancel's verdict says how it knows**: `termination_verified` only with a means. A cancelled job writes no completion, or it
  would race the drain.
- **A cancel never kills a wrapper that stops its tree**: its exit is what a later daemon takes for the job's.
- **A task never waits on input with nothing to wake it**: a frame that would leave it so queues it, or it hangs for ever.
- **A question answered while its turn runs is read at the turn's end** (`end_turn`), or the answer is lost.
- **Every outbox settle names its delivery receipt**, and a reader invents none for a post that has none.

## Children and wrappers

- **Every child goes through `children::spawn`; never call `waitpid(-1)`.** The sweep reaps one started another way, and its
  `wait()` fails with `ECHILD`.
- **The daemon spawns a wrapper with no `pre_exec`**: that forks, and copies the daemon's page tables.
- **A pid can be reused**: alive is `wrapper_alive(pid, job)`, which reads the command line. An empty one is a process in the
  middle of its exec, not a dead one.
- **A read of `/proc` that fails is not an exit** (`Read::Failed` is not `Gone`): taken for one, a running job is settled as dead.
- **A spool marker is made empty, then filled**: a marker with no pid is being written, never a dead wrapper's.
- **Once its command has started, no failed write ends a wrapper**: it tries a full disk again and keeps what is left.
- **A wrapper that will linger writes its marker before its report**, since a reader that takes the report removes the pid file.
- **In the operator's own view nothing a job left is stopped unasked** (`OWN_RUNTIME`): it may be his program.
- **A move into a cgroup by `cgroup.procs` waits for an RCU grace period**: a command is born in it (`CLONE_INTO_CGROUP`).

## Money

- **A limit that notifies refuses nothing** but a pinned one; the hard multiple does. 0 is no limit.
- **A task's spend is its parent's too**: never add the two.

## Tests

- `cargo nextest run --workspace -E 'package(theseus-kernel)'`, never `cargo test -p`.
- `tests_frames.rs` is the golden of every frame: a refactor leaves it byte-identical.
- `tests/children.rs` and `tests/tree.rs` are binaries of their own: a sweep reaps any child of its process.
- A kernel view holds the store open: drop it before a simulated crash reopens the store.
- To show a held runtime worker, run the daemon with `TOKIO_WORKER_THREADS=1`.
