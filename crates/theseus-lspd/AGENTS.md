# theseus-lspd

The language-server broker: a program of its own, run by the service manager, that holds one warm server on one project behind a unix socket. The
daemon connects to it and never runs it. Why: `docs/design/language-servers.md`. How it is run: `docs/lsp-service.md`, `deploy/lsp`.

Key modules: `state.rs` (what each message does; no socket, process or clock), `lib.rs` (the loop), `hub.rs`, `view.rs`, `watch.rs`, `packages.rs`, `setup/`.

## Rules

- **Raise this crate's own version with any change to what the broker does** (`Cargo.toml`, `docs/lsp-service.md`): `update` replaces the running copy only when it
  is higher, and a missed bump leaves the old program running.
- **The setup writes and removes only what is its own**, byte for byte as written, and runs nothing before the yes. Theseus's settings are never written.
- **Nothing of a client's reaches the server but its requests, its documents and their notices**: no settings, no folders, no `exit`.
- **A document's versions only grow for the server, across clients**, or a list for an old text is taken for the new one's.
- **The loop never waits on a peer**: everything sent is queued, and a client that does not read is dropped.
- **A server's words carry its number** (`Heard::Server(n, _)`): one that rested may still speak after the next began. Drop what is not `lives.n()`'s.
- **A view is hard links.** Never open one of its files for writing, which writes the served checkout's: take it away and put another in its place. Ask
  `View::own` before anything under a path is removed: a link above it leads out of the view.
- **Everything in `State` is in the root's paths**; a view's are turned at the edges alone.
- **The hub's rust-analyzer has build scripts and macros off**: it reads checkouts nobody has judged, and those run code.
- **The hub never needs a restart**: it reads its file again and becomes a new program in place when it holds no server.

## Tests and traps

- `tests/broker.rs` (raw messages on a real socket), `tests/setup.rs` (a made-up home, a stand-in service manager), `tests/takeover.rs`.
- ty looks for a module in no folder it was not told of: say a new folder before its file.
- TypeScript's server runs `npm install` by itself unless told not to (`packages.rs`): a probe outside the broker wants a stub `npm` first on `PATH`.
- ty, TypeScript 7 and pyright watch files only through a client that offers to (`watch`); rust-analyzer watches for itself.
