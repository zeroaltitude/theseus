# Code intelligence that gets used (issue 136, build 263)

The language-server board (`crates/theseus-core/src/lsp/`) and its client (`crates/theseus-lsp`) existed, and in 83 days
of the ledger the model called the seven `lsp.*` tools zero times: 52 of 54 server starts died at `initialize`, the two
that came up took about 140 s to be ready against a 1.5 s edit wait, edits in a self task's own tree start no server,
and the `code` family was deferred everywhere. This build makes the servers start, stay up, run confined, and say
what an edit changed. One section per item; items 4 and 5 (symbol reads, references, `fs.grep`'s budget, edit by
symbol) have their own sections, written by their builder.

The evidence items 4 and 5 design from: agents already read code in
slices (nine reads in ten were line ranges) and search with grep, and rarely call a separate tool; a
symbol id and span put INTO the output they already read cut cost where a tool beside it went unused.
So symbol information goes where agents already look, every new tool accepts and returns line spans
that compose with `fs.read {offset, limit}`, and the edit does not require a prior read through one
particular tool.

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
  request in flight (`lsp.stopped`, `why=lru`), and is refused with a sentence when every one is busy or still
  starting. A start reserves its place before it spawns (`lifecycle::Slot`, given back once the server is up, or at
  its failure or cancellation), so starts at once for different roots count against the cap together.
  A server being stopped (to make room, idle, after timeouts) counts too until its stop has ended
  (`lifecycle::Draining`), so a start that comes while another start's eviction waits on that stop is refused
  rather than run beside the server still exiting.
- **Light servers beside a heavy one** (issue 140). The cap is by class: `max_servers` counts the heavy servers
  (rust-analyzer, and the operator's own unless `[lsp.servers.<name>] heavy = false`), and `[lsp]
  max_light_servers` (4) the light ones (ty, pyright, basedpyright, tsgo, typescript-language-server: `lsp::LIGHT`,
  tens of MB each), each with its own LRU stop: a light start never stops a heavy server, so with `max_servers = 1`
  a Python file beside a large Rust workspace does not cost rust-analyzer's cold start again.
- **"Content modified" is asked again** (issue 140). A request answered -32801 (rust-analyzer says it while it
  takes in a change; three code tools in one step on a server just started met it) is asked again up to 4 times,
  waiting 100, 200, 300 then 400 ms, inside the request's own time limit (`theseus-lsp`'s `nav.rs`).
- **A root with no marker is the file's folder** (issue 140). With no marker at or above a file inside the
  workspace roots, its server's root is the file's own directory, never the workspace root above it (a loose
  Python file was served from the whole projects directory, and its references' text mentions walked 606 files).
- **Open documents are capped.** Past `Options::max_open_docs` (64) the client closes the least recently named
  document (`didClose`) and opens it again when a request names it.
- **Language ids** for the LSP specification's languages (go, c, cpp, java, kotlin, ruby, php, csharp, swift, lua,
  shellscript, yaml, markdown, html, css, and the rest), so an operator's server never gets `plaintext` for them.
- **`[lsp] warm`** (empty by default): roots a server is started for after the daemon serves, after the index
  tender's wait (never on the start path), each judged at `proc.run`'s posture as any start is and spawned by the
  board, confined. A root in the self loop's directory or outside the workspace roots is refused, and a start that
  would ask first is not made (no one is there to answer); each is an `lsp.failed` row whose `why` begins `warm:`.
- **A coding place** (`lsp/coding.rs`): a session that edited a code file (`fs.write`, `fs.edit`, `fs.patch`,
  `code.replace` of a file LSP names a language for, not prose or data) or ran a build or test (`cargo
  build/check/test/clippy/nextest`, `pytest`, `go test`, `npm test`, `make`, a gate script, ...), in a private place.
  The deferral's board sees each call the request offered, with its input (`Board::coded`, beside `called`), and
  keeps one bit per conversation in its notes; `TurnRunner::view_of` puts it on the place (`PlaceView::coding`, never
  for a shared place), and the turn takes it with its class and ceiling (`TurnCtx::coding`).

  **The `code` family is offered there through build 262's mechanism, not a second list**: `Terse::at(coding)` adds
  `code` to the `[tools] terse` groups, and every reader of those groups reads it (the catalog's cut in
  `definitions_for`, keyed by the bit so a coding place's catalog is kept apart; `Deferral::terse`, so the board never
  weighs it and `resolve` never hides it, by either mechanism; the tools note's sentence; the families Jev is asked
  about). It is offered **in brief** (each tool in ten words, no parameter prose, `tools_describe` beside it for the
  rest), as a terse group is: listed whole, its 11 tools' full definitions and parameter prose would ride on every request
  of the place, in brief only their names, ten words and schemas' structure do, and nothing in the tests showed a
  reason to send them whole. The place's ceiling
  and a profile's `tools` still decide first what is offered at all: the cut is made after the ceiling builds the
  catalog, and the allowlist narrows the cut catalog. The edit's own turn is offered what it was (a turn's spec is
  fixed for all its loops); from the next turn on, the request's tools change once and are then the same bytes every
  turn. A coding place is never a first request (nothing is edited before one), so the keel-held first-request budgets
  and the census are untouched (`tests_coding_offer::a_coding_place_leaves_every_first_request_as_it_was`). The bit
  is memory only, like the rest of the board's conversation notes: a daemon restart, a session's end or the notes'
  cap (256 conversations) forgets it, and the next edit or build sets it again. With `[tools.defer]` off nothing is
  deferred and nothing is recorded, so nothing changes.

  Since issue 142, with `[tools.defer]` on, the family is no longer listed in brief: its tools load in full, tool by
  tool, as a pick of Jev's does (`turn::defer_step::coding_loads`), and a self build loads them from its first
  request. They join at the next request of the very turn whose call made the place a coding place, not at the next
  turn (`turn::defer_step`'s `defer_coded`, as a `tools_find` of the last loop joins): appended without the provider's
  tool search, and with it surfaced by the harness's own `tools_find` pair, written once after that loop's results,
  its result the `tool_reference`s alone. The turn's `tools.used` row says each was loaded `by: coding`, and the turns
  after carry them from the session's loads, so nothing loads twice.

## Item 2: confinement

Every server the board starts, with no setting, is born (`lsp/confine.rs`):

- under the **light mask**, as an L0 `proc.run` command is (`Sandbox::mask_for`: the floor, the daemon's socket, the
  multiplexers' sockets, the doors). A mask that cannot be made (a daemon that runs as root) is a server that does not
  start;
- with the **operator's umask**;
- with a **memory cap per process**, `[lsp] memory_mb` (12288 by default since build 266, 16384 before; RLIMIT_DATA,
  its heap and private writable mappings), which `cargo`, `rustc` and the proc-macro server it runs inherit.
  RLIMIT_DATA counts mappings, not resident pages: rust-analyzer on this repository peaked at 9.1 GB of it (8.6-8.8 GB
  resident) and died at 8192 ("memory allocation ... failed"); 12288 survived every try of build 266's measurement
  with its checks on, about a third over its need;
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

**A self task's own tree starts no server under this confinement** (`edits::in_tree`, theseus-kq4z4). There a
builder's commands run in L1 (their own namespaces, seccomp, overlays, no network) or watched under the mask, and the
tree's code is the model's; a server with the mask and a cgroup is L0, less than L1. Since build 266 the tree's server
starts inside the builder's own confinement instead: see "Self builds" below. `code.read` and `code.replace` keep the
same rule (`lsp/self_tree.rs`), and so do the `lsp.*` tools since build 266 (their first start for a root is still
judged at `proc.run`'s posture at the gate first).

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
ending it. They run in exactly the confinement the builder's own `proc.run` of the same command gets in that tree,
by the same path (`precheck::place`, which `toolrun/job.rs` shares): the command's class from `[sandbox]` in the
builder's session (`sandbox::bound_of_command`, the gate's rule for a call that asks no sandbox), the job's view
(`sandbox::view_of`), then the build folder, registries and package caches (`Sandbox::for_builder`). A builder whose
cargo runs in L1 (`[sandbox] default = "l1"`, or an `l1_argv` naming it) has its check run in L1 in the builder's view
(the build folder its one read-write directory, the registries its only network), from the calling thread as a
watch's command runs (`probe_run`); one whose cargo runs on the machine has its check run there under the light mask,
the operator's umask and a cgroup of its own under the daemon's, as an L0 job. The environment is the job's (the job
base, the session's variable, the build folder's cargo target and `TMPDIR`, the caches' homes). The row names the
class (`self.prechecked`'s `class`: `l0`, `l1`, or `l0+l1` when `[sandbox]` puts one phase's command in L1 and not
the other's). On the machine, both streams are read as they come, each kept to a head of 1 MiB (L1's bound),
and at the command's end, its limit or the check's cancellation its whole process group and every process left in
its cgroup are killed and the command reaped before the check returns. A check on the machine runs only in a cgroup of its
own: where the daemon's cgroup is not delegated, or one cannot be made, the check is skipped and the branch goes to
its gate as before, because a process that left the check's process group (its own session, a double fork) could
otherwise outlive it and write on while the branch is gated. A failure goes back to the builder's turn
with what the command said (at most 4,000 characters, its head) and the phase (`fmt`, `compile`, `clippy`); the branch is not gated, no try
is used, and no `self.branch.built` row is written. Each check is a `self.prechecked` row (`back`, `clean`,
`skipped`, with its milliseconds). The whole check is bounded at 20 minutes, after which the branch goes to its gate
as before; a tree sent back three times in a row goes to its gate the fourth time. The gate itself is unchanged.

## Item 4: symbol-sized reading and searching

Code: `crates/theseus-core/src/lsp/symbol.rs` (the symbol list, the name path, the widening, the hash,
`Board::ready_for`), `lsp/code_read.rs` (`code.read`, `lsp.definition`'s body, the hover cap),
`lsp/refs_group.rs` (`lsp.references` grouped), `lsp/grep_symbols.rs` (`fs.grep`'s symbols),
`crates/theseus-tools/src/grep_budget.rs` (`fs.grep`'s budget). Tests: `theseus-core/src/tests_code.rs`
and each module's own.

- **`code.read {path, symbol?, line?, kind?}`.** `symbol` is a name or a name path (`Ledger::total`,
  `Ledger.total`, `total`): its last segment is the symbol's name and the others its ancestors in order,
  where an impl block (`impl<T> Display for Ledger<T>`) stands for its type and its trait. A symbol
  named exactly beats an impl block that only holds the name. `line` is a 1-based line inside the
  symbol: alone, the innermost symbol holding it; with `symbol`, the one of that name holding it.
  `kind` keeps one kind (`fn`, `def`, `func` mean a function or a method). From the file's
  hierarchical `documentSymbol` answer (a flat answer works with its container names).
  - The answer: `path: kind Name::path, lines 40-88 (hash 1a2b3c4d5e6f)`, then the rows numbered
    exactly as `fs.read` numbers them (`theseus_tools::fs::numbered_rows`: the same row format, line
    cut, masking and room), so `fs.read {offset, limit}` and `fs.edit` compose; a cut says the next
    offset. `meta` holds `from`, `to`, `hash`, `kind`, `symbol`.
  - **Never a guess.** An ambiguous name is an error that lists every candidate (`kind Name::path —
    lines a-b`); a name not found lists the file's top-level symbols.
  - **The span widens** up over the doc comments, attributes and decorators directly above it, by the
    file's language: Rust `///` and `/** */` and `#[...]` (one line or several, brackets balanced),
    never `//!`; Python `@decorator` (a call over several lines too); TypeScript, JavaScript, Java,
    Kotlin, C#, Swift and the like `/** */` (only `/**` opens one), `@` decorators and annotations,
    `///`; Go, C, C++ and Zig `//` lines and `/** */`. A blank line ends the widening; a file of no
    known language is not widened. rust-analyzer's own range already covers attributes and docs, so
    there the widening changes nothing.
  - **The hash** is SHA-256 of the span's lines joined by `\n`, its first 12 hex characters: a change
    elsewhere in the file does not move it.
  - A `code.read` hands the file over, so it notes it for the stale guard (`fs_stale::noted`, a
    window), as `fs.read` does. So does `lsp.definition`'s body. The runtime binds the read board for
    the `code` and `lsp` families now, as for `fs`.
- **`lsp.symbols`' outline** gives each symbol's whole span (`— lines 40-88`, or `— line 7`), so the
  outline doubles as a size map.
- **`lsp.definition`** returns, for each location (at most ten), the enclosing symbol's body, widened,
  at most 80 lines, then `… N more lines: code_read {path, line: L} or fs_read offset=… limit=… shows
  them`. A location in a file no ready server answers for (outside the answering server's root), or
  inside no symbol, gets the lines around it (2 before, 4 after), as before but in `fs.read`'s rows.
- **`lsp.references`** returns each reference's line, trimmed and cut at 200 characters (`… [line
  cut]`: a minified line can no longer fill the result), in three groups with exact counts on the line
  under the header:
  - *code*;
  - *tests*: a path under `tests/`, `test/`, `__tests__/`, or named `*_test.*`, `*_tests.*`,
    `test_*.py`, `tests_*.rs`, `*.test.*`, `*.spec.*`; and, for Rust only (where inline test modules
    are the way), a line inside a module named `tests`, `test` or `tests_*` that the file's
    `documentSymbol` shows (at most 20 files, 2 s);
  - *text mentions, lexical*: whole-word hits of the name the server does not count (comments,
    strings, docs, other symbols of the same name), from a walk of the server's root (its ignore
    files honoured, hidden files and the floor left out) over the server's extensions and `*.md`,
    bounded at 20,000 files, 2 s and 10,000 hits ("at least" past a bound). A name that is not a word
    (an operator) is not searched, and the result says so.
  - Rows go in pages of 60, ordered by group, file, line; `page` (from 1) takes the next, and the
    result names it. The header keeps its old first line (`N references to `x` in M files:`).
- **`lsp.hover`** is cut at 4,000 characters with the count of the rest.
- **`fs.grep`'s budget** (in theseus-tools): a content search's rows stop at about 20,000 characters
  (5,000 tokens), at a whole row. A search cut by the budget or by the DEFAULT `max_results` (200)
  says its TRUE total, `[N matching lines in M files (…searched…); shown: the first K matching lines
  from J files, …]`: past the default cap the files are counted again to their end, without keeping
  rows, within 2 s (past it, "at least"). Then `[narrow it: path=<the directory that holds most of
  them> (it holds n of the N); glob=*.<the commonest extension>; a more exact pattern (\bX\b for the
  whole word, or its definition's form, e.g. fn X)]`. **An explicit `max_results` keeps its meaning
  and its words** (the search stops there and says more may match), and its rows are not held to the
  budget: the caller asked for that many, and the runtime's own result cap (30,000 characters, head
  and tail kept) still applies, as before this build. Its schema and description are unchanged (the first request carries
  them). `meta` adds `shown_lines`, `budget_cut`, and, for a cut default search,
  `matching_lines_total`, `files_with_matches_total`, `total_complete`.
- **`fs.grep`'s symbols** are added in the core's tool path after the tool runs
  (`ToolRuntime::grep_symbols`, beside the edit hook in `toolrun/inproc.rs`), since theseus-tools
  knows no language server. For a successful content search in a private place, each matching row of
  a file whose server is ALREADY up and ready (`Board::ready_for`, which never starts or waits) says
  the symbol it is in, once per symbol in a run of rows: `path:42:text  ← in method Ledger::total
  (lines 40-88)`. One `documentSymbol` per file, at most 20 files, all within 300 ms; no server ready,
  or the bound run out, and the rows stay as they were, silently. Its requests are the grep call's
  `lsp.request` spans; `meta.symbols` says files asked and answered, rows annotated, time, and
  whether the bound cut it.
- **Files a server names** (`lsp/readable.rs`). A definition's, a reference's, an implementation's, a call site's
  and a rename's files, and the text mentions' walk, are read in the daemon, which the server's mask does not bind,
  so each goes through a file tool's read rule for the session first: inside the roots by its resolved path, off the
  floor, not covered by the server's mask, an `fs.read` of it unasked by the gate's policy, a regular file of at most
  4 MiB. One that fails is never read nor opened in a server; its results are left out and the answer counts them
  ("2 results in places this session may not read are left out", `meta.left_out`). A rename that would change such
  a file plans it without showing its lines (its edits computed so the apply writes exactly them), and the apply's
  write of it is judged by the gate as any write of it is (the floor asks).
- **Seen**: no new ledger kind. Each new request is an `lsp.request` span under its call (and so in
  `theseus.lsp.request.duration`), and each result's `meta` says what it did, in the result node.

## Item 5: edit by symbol

Code: `crates/theseus-core/src/lsp/code_replace.rs`. Tests: `tests_code.rs`.

- **`code.replace {path, symbol? | line?, kind?, new_text, expect_hash?}`**, or `{path, edits: [{symbol
  | line, kind?, new_text, expect_hash?}, …]}` (1 to 20 sites of one file). Each site's span is
  `code.read`'s (widened), and its `new_text` replaces the whole span, docs and attributes included.
  Sites are all found and checked first, may not overlap (the outer one alone), and are spliced bottom
  up, all or none. A span is whole lines, so a symbol that shares its first or last line with other code
  (`fn a() {} fn b() {}`, an inline method, a field of a one-line struct: anything but whitespace before
  its range, or after it but a lone `,`/`;` and a line comment, `symbol::shared_line`) is refused, nothing
  written, pointing to `fs.edit`; `code.read` says so of it (`meta.shared_line`). The last line's ending is kept, and a span with CRLF endings gets CRLF on its new
  lines. The result names each site's span before and after with its new hash (so the next replace
  can pass it without a read), then the unified diff.
- **The stale contract**, in order, per site, before anything is written:
  1. `expect_hash` given: refused when the symbol's span hashes otherwise now ("`X` in path changed
     since code_read gave hash h: nothing was written. Read it again (code_read), then replace it.").
     A change elsewhere in the file does not refuse it.
  2. no hash: the session must have read the file through any reading tool that notes it (`fs.read`,
     `code.read`, `lsp.definition`'s body), and the file must be unchanged since (`fs_stale::fresh`,
     whose sentence names the re-read).
  3. neither: refused, "path was not read in this session, so a replace by address has nothing to
     check against: nothing was written. Read the symbol first (code_read {path, symbol} returns its
     body and a hash to pass as expect_hash), or read the file, then replace."
  - **Why rule 3, when `docs/design/stale-edit.md` §2 rejected a required read for `fs.edit`.** An
    `fs.edit` carries its own proof that the model saw the text (its `old_string` must match), so a
    missing note costs nothing there. A replace by address carries none: with no hash and no read,
    nothing ties `new_text` to what the file holds, and a whole symbol is replaced from memory. The
    refusal is answerable in one call (a `code.read`, which is itself the proof), so a self session
    is not stopped dead: it reads and replaces. `fs.edit` keeps its own rule unchanged.
- **The write is `fs.edit`'s path.** One `Write` resource for the gate (the floor, approvals, the
  outside-roots label: `decide_in` names the file); its first call for a root is judged at `proc.run`'s
  posture as the `lsp.*` tools' are (`lsp::gate` now takes the `code` family, and `code.replace`'s
  write is the path it judges); `write_atomic` with the call's umask; `fs_stale::wrote` (a window);
  `meta.diff` as the file tools give it; and it is in `lsp::edits::EDITS`, so the edit block's
  diagnostics ride on its result exactly as on `fs.edit`'s (track A's delta applies to it unchanged).
  It counts as an edit for the turn's progress (`turn/progress_step.rs`).
- **Rewind and the edits mode.** `code.replace` is in `rewind::FILE_TOOLS`: its file is kept before it
  writes (an async tool's edit files are now kept first and settled after, as a core's are,
  `toolrun/inproc.rs`), so a session's rewind restores it. It is in the `edits` grant's tools
  (`policy/grants.rs` `EDIT_TOOLS`, the file-editing tools judged as one Write resource each), as
  `fs.edit` is; a server start it would cause is still judged after the mode (`lsp::gate`).

## Item 6: rename hardening and navigation

Code: `lsp/rename.rs` (the check, the session key), `lsp/txn.rs` (the all-or-nothing write), `lsp/calls.rs`
(`lsp.implementations`, `lsp.calls`); the client's requests in `crates/theseus-lsp/src/nav.rs`. Tests:
`tests_lsp_nav.rs`, `lsp::txn`'s unit tests, `theseus-lsp` `types::tests`.

- **`prepareRename` first.** `lsp.rename.plan` asks the server whether the name may be renamed where the call names
  it (when its `renameProvider` offers `prepareProvider`). A refusal (`null`, or an error) is the plan's error
  ("fake will not rename `def` at a.fake:1: `def` is a keyword and cannot be renamed"); its range is the identifier's,
  and that text is the old name the edits are checked against. A server with no check, or one that leaves it to the
  client (`defaultBehavior`), is checked against the name the call gave.
- **The edits are checked against the old name** (`rename::fits`). Every span a server's edit replaces must be the old
  identifier (a raw identifier's `r#` aside), and its new text the new name or a form a server writes to keep a
  shorthand's meaning: `old: new` or `new: old` (a shorthand field or a destructuring, in Rust and TypeScript), `old as
  new` or `new as old` (an import or export specifier). Any other span refuses the whole plan with where it was and
  what was expected: a server whose view of a file is behind the disk (watcher lag, a file `proc.run` wrote) places its
  edits at wrong offsets, and only overlap was checked before.
- **One session's plan is its own.** Plans are kept by (session, digest), the newest 32; `lsp.rename` in another
  session is refused ("no rename plan of this session ... has digest"), nothing written. The session is the call's
  reads binding's (`theseus_tools::reads::Reads::session`, a default method; the runtime's binding names it). The
  gate's plan, which is not bound to a session, lists the files of any plan by that digest, so the writes are judged
  as the run would make them; the run then asks by its session.
- **All or none** (`lsp/txn.rs`). Every file's new text is written to a temporary file beside it (its permissions
  kept, synced) before any file is touched; a failure there removes them and writes nothing. Then each is renamed into
  place, in order, the replaced ones listed; a failure partway puts each replaced file back from its before-text,
  newest first, and the error says which (and names any that could not be put back). Servers are told of every file
  either way.
- **`lsp.implementations {path, line, symbol, occurrence?, page?}`** (`textDocument/implementation`): each
  implementation with its line (`path:line: text`, the line trimmed and capped at 200 characters as references' rows
  are), sorted and deduplicated, in pages of 60 with the true count.
- **`lsp.calls {path, line, symbol, occurrence?, direction?, depth?, page?}`** (`prepareCallHierarchy`, then
  `callHierarchy/incomingCalls` or `outgoingCalls`): who calls the function (`incoming`, the default) or what it calls
  (`outgoing`), walked level by level to `depth` (1 by default, at most 3), each call site a row under the function it
  was met from (`← caller (function) path:line: text`, indented by level). A function met again is shown, not walked
  again; the walk stops after 200 functions asked about (`calls::MAX_NODES`) and says so. Pages of 60, the true count
  of calls and functions in the head and in `meta` (`count`, `functions`, `depth`, `capped`, `page`, `pages`).
- The client advertises `implementation` and `callHierarchy`; the fake answers `prepareRename` (a keyword refused),
  `implementation` (its `impl` lines), the call hierarchy (each `def`/`fn`/`function` an item, its calls the whole-word
  uses of another's name in its lines), a shorthand `{ NAME }` renamed `{ NAME: NEW }`, and, with `--rename-skew`
  (`Config::rename_skew`), edits one column off.
- Both tools are reads in the `code` family, in `lsp::NAMES` (11) and the template's `[policy.tools]` lines; no
  setting.

## Item 7: what answered, in every result's meta

Code: `lsp/meta.rs`, stamped by the in-process run's result hook (`toolrun/inproc.rs`, beside the edit block's).
Test: `tests_lsp_nav::every_result_says_its_server_version_root_and_freshness`.

Every `lsp.*` and `code.*` result's `meta.server_state` is `{server, name, version, root, index, diagnostics}`: the
board's name for the server, its own name and version from its `initialize` answer (`server_info`), the root it
serves, its index `ready` or `loading` (`not started` when no server is up for the call's file), and the call's file's
diagnostics `fresh` (the last list pushed is for the file's open version), `stale` (an older one), `unversioned` (a
server that sends no versions), `none` (none pushed: a pull server's lists are asked for by `lsp_diagnostics` and
edits), or, for an edit's block, its own word (`pending`, `mixed`). The file is the call's `path`, else the first file
a rename wrote or a listing named. LSP answers depend on the server's version, settings, index and timing; with this
the ledger can say why two answers to the same call differed.

## Pointers at the point of use (issue 142)

Code: `lsp/pointers.rs`, called by the in-process run's result hook (`toolrun/inproc.rs`) after `grep_symbols`.
Tests: `tests_code_pointers` (both pointers, each way), `lsp::pointers` (the pattern, the total, the rule, the line).

The code tools went unused because read and grep work everywhere (issue 142: 31 reads, 32 greps, no code-tool call in
three self builds). So where a server is ALREADY ready, the result of the universal tool says in one line what the code
tool would have given, with the numbers of that very call:

- `fs.grep` whose pattern is one identifier (`Foo`, `\bfoo_bar\b`), content mode: the identifier's definition is
  found among the hits (a hit file's `documentSymbol` of that name, at its line; else `textDocument/definition` from
  the first hit) and `textDocument/references` asked with `includeDeclaration` false. Counted are the references in
  files the session may read. The result ends with
  `[grep matched 212 lines in 40 files; lsp_references has the 14 true uses of `Foo` in 6 files (no comments, strings
  or look-alikes): lsp_references {"path": "/w/src/foo.rs", "line": 12, "symbol": "Foo"}]`, the grep's figures
  being its true total (`grep_budget`'s, "at least" when the count stopped).
- `fs.read` of a code file (`lsp::coding::code_file`) over 400 lines with no offset, limit or pages: one
  `documentSymbol`, and the result STARTS with
  `[this file is 2,400 lines with 85 symbols; code_read reads one by name (Ledger::total is 48 lines): code_read
  {"path": "/w/src/ledger.rs", "symbol": "Ledger::total"}]`, the example being the file's largest function or method
  whose name path reads it alone.

What holds them:

- Never a start and never a wait: `Board::ready_for` only. No server ready, nothing is asked or said.
- Bounded: a grep's symbols, definition and references within 1.5 s (`GREP_WITHIN`), a read's one `documentSymbol`
  within 300 ms (`READ_WITHIN`, the grep symbols' bound); past it, nothing is said and the request is cancelled.
- Only when the code tool is better (`pays`): a grep of 10 lines or more whose references are fewer than its lines and
  either a third fewer (lines >= 1.5 x references) or in fewer files; a read of a file over 400 lines.
- Once per pattern or file in a conversation: the board keeps what each session was pointed at or asked about
  (`Pointed`, `grep:IDENT` and `read:PATH`, 512 sessions), so a pattern asked once is not asked again either.
- A private place, a successful call, as the edit block.
- Inside the result's budget: at most 250 characters, and only when the result with the line still fits its cap
  (`[tools] result_max_chars`, or `fs.read`'s own 100,000); the full form gives way to a shorter one (without the
  parenthesis, or the symbol count), and none is added rather than a budgeted row pushed out. The result's
  `meta.pointer` is `{to, ms}`.

The code tools' descriptions say in their first sentence what they do better than `fs_read` or `fs_grep` (exact,
smaller, following types), because that sentence is what the menu's gloss and Jev's `tools.v1` options show. The
self builder's rules (`rsi/backlog/brief.rs`, rule 7) name `lsp_references`, `code_read` and `lsp_rename_plan` then
`lsp_rename`.

## Self builds: a server inside the builder's confinement, and memory first (issue 142, build 266)

Until build 266 an edit in a self task's own tree started no server, so 25 of 26 self-build edits came back with no
errors. Now the tree's server starts **inside the builder's own confinement, never looser** (`lsp/self_build.rs`):

- **Where.** Exactly where the builder's own `proc.run` of the server's command would run, by the one path the pre-gate
  check takes (`rsi::precheck::place`, after `precheck::job_env`): the class `[sandbox]` gives that argv in the
  builder's session, then the build folder, registries and package caches (`Sandbox::for_builder`).
  - **L1** (the class says L1): the builder's view (the tree read-only under overlays, the build folder its one
    read-write directory, the registries its only network, the floor and the daemon's socket hidden), through the
    daemon's own binary in its `mcp-sandbox` role (`self_build::spawn_l1`; the role's init holds the server, a stop's
    SIGTERM to its group stops it, the daemon's death ends it). The role's spec now carries the view's `rw` binds
    (`theseus_kernel::mcp_l1::spec`); an MCP server's view is a job's, whose `rw` is always empty.
  - **The machine** (the class says L0): the light mask for the job's environment, the operator's umask, and a cgroup
    of its own under the daemon's, which it never starts without (`Confine::cgroup_required`), as the pre-gate check
    never runs without one.
  - Either way: the job's environment (the job base, the session's variable, the build folder's `CARGO_TARGET_DIR` and
    `TMPDIR`, the caches' homes), and `[lsp] memory_mb` as RLIMIT_DATA on top (the role, its init and the server
    inherit it in L1).
- **Judged** as that `proc.run` is: the policy at `proc.run`'s posture for the server's argv, then the self session's
  fail-open and its L1 in its own tree (`rsi::own_tree`). A start that would still ask, or meets the floor, is not
  made: no one is there to answer.
- **When.** When the task starts work (`backlog_run` calls `Core::lsp_self_warm`: in the background, so its first edit
  is not cold), at its first edit of a file the server serves (`fs.edit`, `fs.patch`, `fs.write`, `code.replace`), and
  at a `code.*` or `lsp.*` call (an `lsp.*` start is judged at `proc.run`'s posture at the gate as well). No server
  starts in a self session's own tree under the board's own L0 confinement any more.
- **On the machine, as the builder's own `proc.run` there** (review r2, findings 1 and 2): the server is a run of the
  loop's own (issue 99): its processes carry the watch's mark (`THESEUS_RUN_MARK`), the watch looks at it from before
  its start until it has ended (a `self.run` row, kind `language server`), and the start's notice (a self session's
  fail-open, a `notify` posture) is a `tool.notified` row, once per tree and server. Every stop of a server with a
  cgroup of its own (the board's stops, its leader's death, the daemon's stop) kills what that cgroup holds, whatever
  group or session it moved to, and removes it.
- **Only its own server** (review r2, finding 3): a self session's edit, `code.*` and `lsp.*` in its tree reuse only a
  server started in that tree's builder's confinement and stop any other first (`lsp.stopped`, why `self tree`); no
  other session's start under the board's confinement is made for a root inside the self loop's directory, as `[lsp]
  warm` refuses one there. A compile stop also waits for a start in flight in the tree and stops it.
- **When not**, and said: `[lsp] self_builds = false`; no confinement to be had (no cgroup of its own on the machine, a
  daemon that cannot start L1); a start that would ask. The edit's `meta.lsp` is `{"not_started": "self tree", "why":
  ["rust-analyzer on <root>: <why>"]}`; a `code.*` call is refused with the reason; a start at the task's start that
  cannot be made is `lsp.failed`, its why beginning `self tree:`. Health's `confinement` line for such a server says
  "in the builder's L1 view" or the mask, and "a self task's tree, confined as its builder's commands are".
- **Light** (`[lsp] self_light`, on): in a self tree rust-analyzer runs with `procMacro.enable`,
  `cargo.buildScripts.enable` and `checkOnSave` off (in `initialize` and in its `workspace/configuration` answers), the
  `unresolved-proc-macro` diagnostic off, and the client waits for no check after a save. Other servers are
  unchanged.
- **Not beside its own compile** (`[lsp] self_during_compile`, off): before the same task's build or test `proc.run`
  (`build_hold::is_build` or `coding::build_command`, at `hold_for_memory`), and before its pre-gate check and gate
  (`rsi::pr::attempt`), the servers up in its tree stop: `lsp.stopped`, why `compile`, `said` "rust-analyzer on
  <root> was stopped while this task's build runs ([lsp] self_during_compile = false); its next edit starts it again".

**Memory, for every server** (`lsp/guard.rs`):

- `[lsp] min_available_mb` (4096; 0 turns it off): while any server is up, `MemAvailable` from `/proc/meminfo` every
  3 s. Under the floor the largest server (by the resident memory of its process and every process below it) is
  stopped, one per look: `lsp.stopped`, why `memory`, `said` "rust-analyzer on <root> was stopped: the machine had N MB
  available, under [lsp] min_available_mb = M"; the next result of an edit or a code tool on that root carries the same
  line once (`meta.stopped`). No heavy server starts under the floor: "... was not started: the machine had N MB
  available, under [lsp] min_available_mb = M".
- `[lsp] memory_mb` (12288, was 16384): a server that ends with Rust's "memory allocation of N bytes failed" at its
  log's tail reached it: its `lsp.failed` why and the next result on its root say "rust-analyzer on <root> was stopped:
  it reached its memory cap, [lsp] memory_mb = N", not a bare crash.

**Measured** on the M1 Max, rust-analyzer 1.98.1 on this workspace (build 266, `meas/ra-266.md` in the build's
report), three tries:

| Config | Ready | Server at rest (RSS + swap) | Peak, server and its processes | VmData peak | Edit to its error, p50 |
|---|---|---|---|---|---|
| All on (the daemon's preset), empty target | 70 s | 8.6-8.8 GB | 16-19.6 GB (its `cargo check`) | 9.04-9.11 GB | 7-10 s (rustc) |
| Proc macros and build scripts off | 9 s | 7.2-8.0 GB | 18 GB (check-on-save still on) | 8.2-8.5 GB | 0.86 s (its own analysis) |
| All on, under RLIMIT_DATA 12288 | 69-105 s | 8.6-8.8 GB | 14-17 GB | 9.04-9.07 GB, no death | 8.6-8.8 s |

A self build's own compile takes about 9 GB; the owner's machine has 23 GB, about 17 GB after the OS and the daemon.
All on does not fit beside a compile, so the defaults are: light in self trees (check-on-save off too), stopped while
the task compiles, the floor for every server, and a cap of 12288 (the lowest tested that survives, about a third over
the 9.1 GB peak; 8192 died in build 263). `self_light = false` costs about 1.3 GB more and 70 s cold starts.

## Tests, by item

All through `scripts/routine-test.sh` (gate isolation), the theseus-core ones on the M1 Max:

- Item 1: `tests_lsp_life` (timeouts, probe, LRU stop, loading note, cold first edit, `[lsp] warm`), `lsp::resolve`,
  `lsp::coding`, theseus-lsp `fake` (LRU close, language ids); the coding place: `tests_coding_offer` (a fresh place
  is not offered `code`; after an edit of a `.rs` file the next turn offers it in brief, by either mechanism, the same
  bytes the turn after; an edit of prose does nothing; first requests unchanged; a shared place never; the ceiling
  and the profile's allowlist filter first), `tools_defer::board::a_code_edit_or_a_build_makes_a_coding_place`,
  `tools_defer::terse::tests::a_coding_place_adds_the_code_family_to_the_groups_in_brief`.
- Item 2: `tests_lsp_confine` (a real child through the daemon's spawn: the socket and the floor hidden, umask 0027,
  RLIMIT_DATA, only the job environment, its own cgroup).
- Item 3: `lsp::delta`, `tests_lsp_life::an_edits_block_shows_what_changed_since_the_last`, `rsi::precheck`,
  `rsi::tests_pr::gate_precheck` (the whole propose call), and the check's confinement beside the builder's own job
  (`rsi::tests_pr::own_tree::builder_folder::an_l0_builders_precheck_runs_as_its_own_command_does`,
  `an_l1_builders_precheck_runs_in_its_own_commands_view`).
- Item 4: `tests_code` (read by name path and line, candidates, widening, outline spans, definition body, references
  grouped and paged, grep symbols), `theseus-tools` `grep_budget`, per-module unit tests.
- Item 5: `tests_code` (read then replace, refused after a change, hash, candidates, several sites, overlap, the gate's
  one Write, the block as the delta, a rewind restoring a replace), `policy::grants::tests`.
- Item 6: `tests_lsp_nav` (prepareRename refusal, skewed edits refused, alias form, session key, implementations, the
  call hierarchy to its depth, pages), `lsp::txn` (all written; a failure in the middle puts back what was replaced;
  an unwritable file in the middle writes nothing).
- Item 7: `tests_lsp_nav::every_result_says_its_server_version_root_and_freshness`.
- Self builds (issue 142): `rsi::tests_pr::own_tree_edits::self_server` (a real child through the self-tree path on
  the machine cannot see the socket or the floor and has the build folder's environment and the cap; an edit comes
  back with the new errors; no cgroup or `self_builds` off starts nothing and says why; `code.read`; a build of the
  same task stops its server first, another task's does not; the start at the task's start), `self_confined` (review
  r2: a real child in a real delegated cgroup whose setsid grandchild is gone after each stop and its cgroup removed;
  the mark, the watch's run from start to stop, the notice once; a non-self start refused and an unconfined server
  not reused), theseusd's
  `lsp_self_l1` (a real child through the L1 role: the socket and the floor hidden, only the build folder writable,
  the cap), `theseus_kernel::mcp_l1::tests::a_builders_read_write_folder_is_bound_and_a_jobs_view_binds_none`,
  `lsp::self_build::tests` (light settings), `tests_lsp_guard` (the floor's stop and its line, no heavy start under
  it, a floor of 0, the cap's line), `config::lsp::tests`.

## Left for later

Not in this build, by the brief: code actions and `workspace/executeCommand` (a captured `applyEdit` into a plan, as
the audit's §4.6 lays out); the L1 view for servers outside self trees (a self task's own tree has it since build
266); a
tree-sitter fallback (outline and edit by symbol with no server); a persistent index. Also left: a concurrent,
failure-tolerant `lsp.diagnostics` with no path; workspace-symbol fan-out across servers; `typeDefinition`; the
pre-gate check for the join's fix sessions; a per-tree `memory.max` (needs the daemon in a leaf cgroup).

## Tool definitions (items 4 and 5)

`code.read` (Read) and `code.replace` (Write) are the board's tools beside `lsp.*`: registered when
`[lsp]` is on, in `lsp::NAMES` (so the config's `[policy.tools]` catalog and a profile's `tools` know
them), in the template's `[policy.tools]` lines, in the deferred family `code`
(`tools_defer::family`), out of a shared place (`places::offered` offers neither), and out of a frozen
session (`content::local_read` is an allowlist without `code.`; its test says so).
