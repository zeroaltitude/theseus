# Code intelligence that gets used (issue 136, build 263)

The language-server board (`crates/theseus-core/src/lsp/`) and its client (`crates/theseus-lsp`) existed, and in 83 days
of the ledger the model called the seven `lsp.*` tools zero times: 52 of 54 server starts died at `initialize`, the two
that came up took about 140 s to be ready against a 1.5 s edit wait, edits in a self task's own tree start no server,
and the `code` family was deferred everywhere. This build makes the servers start, stay up, run confined, and say
what an edit changed. One section per item; items 4 and 5 (symbol reads, references, `fs.grep`'s budget, edit by
symbol) have their own sections, written by their builder.

## Item 1: servers start and stay usable

- **rust-analyzer resolves.** `rust-toolchain.toml` lists the `rust-analyzer` component, and its bump instructions say
  to keep it (`-c rust-analyzer`). Where a root's pinned toolchain still lacks it, a start of the preset's bare
  `rust-analyzer` runs what `rustup which rust-analyzer` names in the root, else another toolchain's own
  `bin/rust-analyzer` under rustup's home (`stable-*` first, then the newest name), else fails with a sentence that
  names both tries and `rustup component add rust-analyzer` (`lsp/resolve.rs`). A command the operator named, any
  other server, and a host without rustup start as named.
- **Two bounds.** `[lsp] cold_timeout_secs` (120) bounds a request to a server whose index still loads (the first
  requests after a start); `request_timeout_secs` (30) bounds one to a ready server (`Board::bound_for`). The pending
  wait of an edit's diagnostics runs within the same bound, so a cold server's diagnostics still arrive.
- **A timeout cancels; it does not kill.** The request is cancelled at the server (`$/cancelRequest`), and the
  server is asked a probe: a `$/theseus/probe` request, which any server must answer ("method not found") and a live
  main loop answers at once. Answered, the server stays up; unanswered within 5 s it is stopped (`unresponsive`);
  after 3 timeouts in a row it is stopped with no probe (`timeouts`). Each timeout is an `lsp.timeout` fact
  (`method`, `after_ms`, `in_row`, `alive`, `action`), and the next call starts a stopped server again
  (`lsp/lifecycle.rs`).
- **Loading is said.** An `lsp.*` result from a server still loading its index ends with
  `<server>: index still loading: answers may be partial`, the same words for every tool (`lsp::LOADING`, added by
  the result hook, so no tool's own code changes). A cold server's first edit says
  `pending: <server> is starting (index still loading: answers may be partial); its diagnostics for this file
  follow on this session's next edit or lsp result`, never nothing.
- **A cap on servers.** `[lsp] max_servers` (4): a start past it stops the least recently used server with no
  request in flight (`lsp.stopped`, `why=lru`), and is refused with a sentence when every one is busy.
- **Open documents are capped.** Past `Options::max_open_docs` (64) the client closes the least recently named
  document (`didClose`) and opens it again when a request names it.
- **Language ids** for the LSP specification's languages (go, c, cpp, java, kotlin, ruby, php, csharp, swift, lua,
  shellscript, yaml, markdown, html, css, and the rest), so an operator's server never gets `plaintext` for them.
- **`[lsp] warm`** (empty by default): roots a server is started for after the daemon serves, after the index
  tender's wait (never on the start path), each judged at `proc.run`'s posture as any start is and spawned by the
  board, confined. A root in the self loop's directory or outside the workspace roots is refused, and a start that
  would ask first is not made (no one is there to answer); each is an `lsp.failed` row whose `why` begins `warm:`.
- **A coding place** (`lsp/coding.rs`): a session that edited a code file (`fs.write`, `fs.edit`, `fs.patch` of a
  file LSP names a language for, not prose or data) or ran a build or test (`cargo build/check/test/clippy/nextest`,
  `pytest`, `go test`, `npm test`, `make`, a gate script, ...), read from the session's own calls. Build 262 (issue
  135) brings the family offer this belongs in; until it is on `main` the predicate is not wired, so the `code`
  family's offer is unchanged.

## Item 2: confinement

Every server the board starts, with no setting, is born (`lsp/confine.rs`):

- under the **light mask**, as an L0 `proc.run` command is (`Sandbox::mask_for`: the floor, the daemon's socket, the
  multiplexers' sockets, the doors). A mask that cannot be made (a daemon that runs as root) is a server that does not
  start;
- with the **operator's umask**;
- with a **memory cap per process**, `[lsp] memory_mb` (16384 by default; RLIMIT_DATA, its heap and private writable
  mappings), which `cargo`, `rustc` and the proc-macro server it runs inherit. RLIMIT_DATA counts mappings, not
  resident pages: rust-analyzer on this repository peaked at 8.6 GB of it (8.6 GB resident with its checks) and died
  at 8192 ("memory allocation ... failed"), so the default is about twice its need;
- in a **cgroup of its own** under the daemon's delegated one (`job-lsp-<pid>-<n>`, the `pids.max` a job gets),
  removed once it has ended.

**No `memory.max`.** The daemon's delegated cgroup is a thread root: the daemon stays in it (theseus-gyin) and enables
`pids` for its children, which are threaded. Memory is a domain controller, which a threaded cgroup cannot have, and
the no-internal-process rule keeps it off the daemon's own cgroup's children. So a server's cgroup caps its processes,
not its memory, and the memory cap is the per-process one. The start's fact (`lsp.started`'s `confined`: `mask`,
`umask`, `memory_mb`, `memory_by`, `cgroup`, `memory_max`, `why`) and health's `confinement` line say so. A per-tree
memory cap needs the daemon in a leaf of its own unit, which theseus-gyin's design cut rejected; it is not this build's.

The server's **environment** is the job environment (`[tools] proc_env`, whose secret-like names are refused), and
nothing else.

**A self task's own tree still starts no server** (`edits::in_tree`, theseus-kq4z4). There a builder's commands run in
L1 (their own namespaces, seccomp, overlays, no network) or watched under the mask, and the tree's code is the model's;
a server with the mask and a cgroup is L0, less than L1. Building the L1 view for servers is not this build's.

**Measured** (rust-analyzer 1.98.1; `initialize` is milliseconds everywhere):

| Where | Ready | Cold first edit to its error | Warm edit to its error | Peak memory |
|---|---|---|---|---|
| The Rust fixture, WSL (loaded) | 2.5-3.4 s | 2.6-3.6 s | 0.14-0.17 s | 620 MiB RSS, 700 MiB data |
| This repository, M1 Max, empty target | 74-84 s | 90-101 s | 0.68-0.81 s | 8.6 GB RSS (group), 8.6 GB data |
| The same, build scripts already compiled | 22-49 s | 23-50 s | 0.74-0.76 s | 8.6 GB |

## Item 3: the diagnostics delta, and the pre-gate check

**The delta** (`lsp/delta.rs`). An edit's block shows what the edit changed in each file, against the file's last
block (its errors and its text, kept per file on the board, the newest 256):

```text
Errors after this edit:
/w/src/lib.rs (rust-analyzer): 3 errors; 1 new, 2 still present
  /w/src/lib.rs:41:9 error [E0425]: cannot find value `x` in this scope (rustc)
Other files: 2 new errors during this edit, in /w/src/main.rs (2).
```

Errors are matched by code and message, their lines moved by the edit: the old and new texts share a head and a tail,
so an error above the change keeps its line, one below moves by the change's size, and one inside it matches any line
of the new text there. New errors are listed (at most 10, with a count of the rest), fixed and still present counted;
an edit that changed nothing says its one line. A file's first block shows its errors and warnings as before (20
lines) and the block ends `(a first block: later edits show what changed)`. The other files whose errors rose are
named, at most five, with their counts (`meta.lsp.other_files`).

**The pre-gate check** (`rsi/precheck.rs`). After a self branch is committed and before its gate, the gate's cheap
reds are looked for in the builder's tree: `cargo fmt --all -- --check`, then `cargo clippy --workspace --all-targets
-q -- -D warnings` (whose check of every target compiles the tests, as the gate's test build does), the first failure
ending it. They run as the builder's own `proc.run` does: the job environment with the item's build folder (cargo's
target there), the light mask, the operator's umask. A failure goes back to the builder's turn with what the command
said (at most 4,000 characters, its head) and the phase (`fmt`, `compile`, `clippy`); the branch is not gated, no try
is used, and no `self.branch.built` row is written. Each check is a `self.prechecked` row (`back`, `clean`,
`skipped`, with its milliseconds). The whole check is bounded at 20 minutes, after which the branch goes to its gate
as before; a tree sent back three times in a row goes to its gate the fourth time. The gate itself is unchanged.
