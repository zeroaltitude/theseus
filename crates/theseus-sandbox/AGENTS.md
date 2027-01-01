# theseus-sandbox

L1, the native sandbox (`docs/design/m4-boundaries.md` §2.2, §2.4, §7): a job in its own namespaces over a view built from an empty root, as the
operator's uid with no capabilities, under seccomp, below an init whose exit kills the whole tree. Read by the kernel's `job_l1.rs` and `mcp_l1.rs`.

Key modules: `spawn.rs` (the wrapper's side), `init.rs` (pid 1 of the job), `view.rs`, `seccomp.rs`, `egress.rs` (the proxy), `spec.rs`.

## Rules

- **Between the clone and the init's exec, raw system calls only**, on memory prepared before, with every signal blocked: the wrapper may have
  threads, and one of them may hold the allocator.
- **The init runs first in `theseusd`'s `main`**: one thread, the operator's umask.
- **Call `spawn` from the thread that lives as long as the job**: `PR_SET_PDEATHSIG` fires when the spawning thread exits, not the process.
- **No L1 job as root**: Linux applies no process limit to it, so `spawn` refuses.
- **What L1 cannot do without is a `SpawnError` with its stage, never L0 instead.**
- **The view shows nothing it was not given**, and a listed path that resolves to something is covered.
- **A mount target is judged by what it resolves to** (`view.rs`'s `resolved()`), since `mount(2)` follows symlinks. Only "it is not there" may be skipped: any other
  error is a secret left readable.
- **The mask promises what exists when the job starts**: a bind is a live window, and what is written there later at a skipped name is readable. Say
  no more than that anywhere.
- **A limit the process may not raise is set as high as it may be, and said**: never higher than asked, never unset, and never a reason a job cannot
  start.
- **Nothing reads inside a tunnel**: a secret a job holds is contained by the egress list alone.

## Tests and traps

- `tests/contract.rs`: a test per §7 clause in real L1 jobs, unprivileged; `clause_09_root_is_refused` is the one to run as root.
- A test's helper binary under HOME must be bound into the view (`ro_paths`): HOME is an empty tmpfs inside.
- `RLIMIT_FSIZE` caps every file the command writes, scratch included; printed output goes through a pipe, which it does not cap.
