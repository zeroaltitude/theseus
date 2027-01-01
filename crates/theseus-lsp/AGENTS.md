# theseus-lsp

The Language Server Protocol, written by hand: a client for one language server over any two ends. Read by theseus-core's `lsp/` and by the broker,
`crates/theseus-lspd`. Key modules: `client.rs`, `docs.rs`, `diagnostics.rs`, `nav.rs`, `position.rs`, `broker.rs`, `fake.rs`.

## Rules

- **The client spawns nothing and adds no dependency.**
- **It never offers to watch files for a server**: offered, rust-analyzer stops watching for itself and misses what a job writes.
- **An edit is never applied here**: `rename` returns it, and a server's `workspace/applyEdit` is answered `applied: false`.
- **A request never reads a document older than its file**: the open ones are synced with the disk first.
- **A diagnostics answer says how fresh it is**, and a saved document waits, within its bound, for its server's check: without that wait rustc's errors
  are missing and the answer reads "clean".
- **What the broker says wins over the options.**
- **The stop always ends the server**: `shutdown`, `exit`, then the kill.

## Tests and traps

- `tests/fake.rs` runs on tokio's paused clock. `tests/live.rs` is ignored: one test per real server (its header has the commands).
- rust-analyzer, asked by pull, answers with its own analysis alone; rustc's errors come by push after a save. A check's end may arrive before its push.
- TypeScript 7's server answers `shutdown` and ignores `exit`. ty and TypeScript 7 only pull diagnostics; pyright pushes.
- typescript-language-server waits for ever without `node_modules/typescript`, unless `tsserver.path` is set.
- rustup's `rust-analyzer` proxy follows the pinned toolchain, which may lack it: set `THESEUS_LSP_RUST_ANALYZER` to a toolchain's own binary.
