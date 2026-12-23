# theseus-lsp

The Language Server Protocol, written by hand: a client for one language server over any two ends, with no core. Read by
theseus-core's board (`crates/theseus-core/src/lsp/`), which connects to services and starts none (issue 143), and by
the broker that holds them (`crates/theseus-lspd`). L3 hooks its diagnostics into `fs.write`, `fs.edit`,
`fs.patch`, `code.replace` and `lsp.rename`.

## What is here

- `src/framing.rs`: `Content-Length` messages over any tokio stream, whatever the read sizes.
- `src/jsonrpc.rs`: messages classified by their fields; LSP's error codes.
- `src/client.rs`: `Client`, `Server` (what the caller hands over), `Options`, `Error`, `Event`, readiness, the
  server's own requests, the stop.
- `src/docs.rs`: document sync (full text, a version per document), the resync from disk before each request,
  `file_changed`.
- `src/diagnostics.rs`: pushed and pulled diagnostics, and `Client::diagnostics`, the bounded wait L3 calls, with the
  wait on a server's check after a save (`Options::check_token`).
- `src/nav.rs`: definition, references, hover, document and workspace symbols, implementations, the call hierarchy
  (prepare, incoming, outgoing), and rename's check (`prepare_rename`, build 263; before it the capability was
  advertised and never sent) and edit.
- `src/position.rs`: `locate`, the tools' addressing (a 1-based line and a symbol's text, made a UTF-16 position).
- `src/types.rs`: the hand-written types; `src/uri.rs`: file URIs.
- `src/broker.rs`: what a client and `theseus-lspd` say to each other beside LSP (`Attach`, `Hello`, the status, the
  errors for a second client and a wrong root).
- `src/spawn.rs`: a plain spawn: the broker's, the tests' and the probe's.
- `tests/live/servers.rs`: the servers the live tests start, with their quirks.
- `src/fake.rs`, `src/bin/theseus-lsp-fake.rs`: the scripted fake server (since build 263 it also answers
  `prepareRename`, `implementation` and the call hierarchy, `--rename-skew` sends a rename's edits one column off, and several
  symbols on one row are each spanned by characters, up to the next one's word).
- `fixtures/`: one small project per language for the live tests.

## Invariants

- **The client spawns nothing.** The caller hands over the two ends: the daemon's are a broker's socket.
- **What the broker says wins over the options**: how the server reports readiness, and the token of its check after a
  save (`Shared::expects_status`, `Shared::check_token`). A broker that names no token has no check to wait for.
- **The client watches no files for a server, and never offers to** (`didChangeWatchedFiles` without dynamic
  registration, theseus-m9hj): offered, rust-analyzer stops watching for itself and misses what a job writes in
  every file the client has not opened. The client still announces its own writes (`file_changed`).
- **An edit is never applied here.** `rename` returns the `WorkspaceEdit`; `workspace/applyEdit` from a server is
  answered `applied: false`.
- **Open documents are capped** (build 263): past `Options::max_open_docs` (64) the least recently named document
  is closed (`didClose`), and opened again when a request names it. `Client::is_ready` is readiness now, no wait.
- **A `$/` request is answered at once by the fake** (a probe), as a live server's main loop answers it; the fake's
  `stall` answers nothing after `initialize`, a hung server.
- **A request never reads a document older than its file**: every request about a document syncs the open documents
  with the disk (modification time and size) first.
- **The stop always ends the server**: `shutdown`, `exit`, then the kill after `exit_grace` (1 s). The last clone
  dropped without a stop kills it at once.
- **A diagnostics answer says how fresh it is** (`Freshness`): pulled or pushed for the current version, or stale
  when the bound ran out.
- **A saved document waits for its server's check** (theseus-c6hv). A server with a check token (`Options::check_token`,
  or the broker's; rust-analyzer's is `rust-analyzer/flycheck/`) runs a check after a save and pushes its errors. For such
  a server `file_changed` opens and saves a file it has not opened, and `diagnostics` of a document whose current
  version was saved waits, within its own bound, until every check begun since the last save (of any document) has
  ended, then adds the list pushed for this version to the pulled one, each item once. A check is waited for only if
  it begins within `CHECK_GRACE` (1 s) of the save, or of the server's readiness if later (a loading server checks
  only once loaded). A check past the bound is `Stale`. A server without a check token, and an unsaved document, wait
  for no check.
- No new dependencies: `url` and `libc` were already in the lockfile.

## Tests

- Unit tests in each module (framing split and joined, the position helper on multibyte text, the types' shapes).
- `tests/fake.rs`: the client against the fake, in this process over pipes and as a process (the stop's kill, a
  crash, a dropped client). The waits on a check run against the fake's `PullAndCheck` (its pull answers `ERROR`
  lines; its check, begun 50 ms after a save, pushes `ERROR` and `CHECK` lines) on tokio's paused clock, so each
  asserts its wait exactly.
- `tests/live.rs`: ignored; one per real server, with one command each (the file's header says which variables name
  the servers). `cargo nextest run -p theseus-lsp --run-ignored only --no-capture -E 'test(=live_ty)'`.
  `live_rust_analyzer_reports_rustcs_errors_after_an_edit` replays theseus-c6hv's two edits as L3 makes them, each
  needing its error from rustc.

## Traps

- TypeScript 7's server (`tsc --lsp --stdio`) answers `shutdown` and ignores `exit`: only the kill ends it.
- ty and TypeScript 7 only pull diagnostics; pyright pushes. rust-analyzer, offered the pull, answers it with its own
  analysis alone (by default that misses rustc's E0277 and E0425), and pushes `cargo check`'s errors, labelled with
  the document's version at the push, after a save, and once after its workspace loads. Hence its check token
  (above). Its check begins 60 to 80 ms after the save (a 50 ms debounce); a save during a check cancels it at once.
  Its experimental diagnostics give some of rustc's errors by pull. Their false ones are of two kinds on this repository
  (E0277, E0282; issue 162 counted every file of a clean main), so the example service turns those two off.
- A server may write a check's progress end before that check's push, in one turn of its loop. So after a check
  ends, a pull is asked again unless the first was sent after the end arrived: its answer comes after the push.
- typescript-language-server waits forever on a project without `node_modules/typescript` unless
  `initializationOptions.tsserver.path` is set (its preset takes the path).
- rust-analyzer needs rustup's `cargo` first on `PATH`, or it never loads the workspace; its readiness is
  `experimental/serverStatus`'s `quiescent`, which the preset waits for.
- Under `cargo nextest`, rustup's `rust-analyzer` proxy reads the inherited `RUSTUP_TOOLCHAIN`, the pinned toolchain,
  which has no rust-analyzer: the live tests' server exits at once ("the server closed its stdout"). Set
  `THESEUS_LSP_RUST_ANALYZER` to a toolchain's own binary (`~/.rustup/toolchains/<toolchain>/bin/rust-analyzer`).
