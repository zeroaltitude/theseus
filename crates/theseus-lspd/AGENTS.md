# theseus-lspd

The language-server broker (issue 143): a program of its own, run by the machine's service manager, that holds one warm
language server on one project behind a unix socket. The daemon connects to it (`crates/theseus-core/src/lsp/conn.rs`)
and never runs it. Why: `docs/design/language-servers.md`. How it is run: `docs/lsp-service.md`, `deploy/lsp`.

## What is here

- `src/config.rs`: the one file a service reads (TOML), and the hash of what the server is started with.
- `src/state.rs`: what each message does, with no socket, process or clock: ids, document versions, readiness, the
  server's own questions, what a leaving client leaves.
- `src/lib.rs`: the server started, the handshake, the socket, the loop, the stop; `status`, the `--status` client.
- `src/watch.rs`: the root's files, for a server that does not watch them itself.
- `src/packages.rs` (issue 154): where a Python or TypeScript project's installed packages are, a git worktree's in its main
  checkout, and the settings that say so to ty.
- `src/view.rs` (issue 154): the tree a server reads in place of its root (`view = true`), where a client's added files are
  and its removed ones are not; and its paths turned both ways.
- `src/hub.rs`: `--hub` (issue 144): a broker started per (language, workspace root) at a client's ask, under the
  folders its own file serves, within a memory budget, stopped when it idles; as transient units (`systemd-run --user`)
  or its own children (`launch = "direct"`, for tests). Its rust-analyzer must say build scripts and macros off.
- `src/setup/` (issue 161): `theseus lsp setup`, `--remove` and `update`, which `theseus lsp` execs this program for. `machine.rs`
  looks (and runs nothing), `hub_file.rs` writes the hub's settings, `own_code.rs` has the always-on servers of this repository
  (`deploy/lsp`, built in), `files.rs` keeps the list of what was written, `place.rs` its few places and what Theseus's settings say,
  `units.rs` asks systemd, `proof.rs` asks one question, `mod.rs` is the order of it all.
- `src/main.rs`: `[--hub] --config FILE [--check | --status]`, `setup`, `update`, `--version`.

## Invariants

- **The version is this crate's own** (`Cargo.toml`), not the workspace's. **Raise it with any change to what the broker
  does**: `update` replaces the copy the services run only when it is higher, and `docs/lsp-service.md` names the current one.
- **The setup writes and removes only what is its own**: at a place of `place.rs` or `own_code::places`, on its list, a plain file, byte
  for byte as written (`files::Whose::Ours`). A unit is its own only if systemd reads it from such a file with no drop-in but the
  setup's. Nothing is run before the yes. Theseus's settings are never written: `<state>/lsp/lsp.toml` is
  (theseus-core's `lsp::own` reads it where the settings have no `[lsp]`).
- **The hub never needs a restart**: it reads its file again when it changed (`read_again`), and becomes a new program in place when it holds
  no server (`newer`: the listening socket is handed over by `exec`).
- **The socket exists only while the server is up**: made (0600) after `initialize` is answered, removed at the end.
- **One client at a time.** Every connection's first message is read by `door`; only an `initialize` for this root
  attaches; a status request is answered beside the client.
- **Nothing of a client's reaches the server but its requests, its documents and their notices**: no settings, no
  folders, no `initialize`, `shutdown` or `exit`.
- **A document's versions only grow for the server, across clients** (`State::versioned`), so a list for an old text is
  never taken for the new one's.
- **The loop never waits on a peer.** Everything sent is queued; a client that reads nothing past 64 MB is dropped. The one time
  it waits is a rest (`Lives::rest`, issue 159): `Clients::meanwhile` answers a status and takes a new client (or lets one go) at
  once, and keeps everything for the server in `later`, in order, read first after it. Nothing of a client's reaches a server
  between its `exit` and the next one's `initialized` (`State::between`): rust-analyzer ends at such a word.
- **A server that answered its `shutdown` is not waited for** (`LEAVE_WITHIN`): what is left is giving its memory back.
- **A server's words carry its number** (`Heard::Server(n, _)`): one that rested may still say something, or end, after the next
  one began. Drop what is not `lives.n()`'s; an old one's end is not the broker's.
- **A rest keeps the client and its documents** (`State::texts`, only with `[rest]`). A document changed by a part of its text cannot
  be opened again, so the server does not rest while one is open. Theseus sends whole texts.
- It holds no secret, and answers its own user alone (the socket's mode, and the peer's uid).

## Tests

`tests/broker.rs`: the broker in this process before theseus-lsp's fake, raw messages on a real socket. `tests/deploy.rs`:
the example configs and the served-checkout script. `tests/setup.rs`: the setup on a made-up home with a stand-in service manager that runs
what it starts. `tests/takeover.rs`: a hub whose program is replaced. `src/hub.rs`'s own tests: the folders
it serves and refuses, and its refusal of a rust-analyzer that would build. End to end, with the real binaries and a real daemon:
`crates/theseusd/tests/lsp.rs`.

- **`watch_offered`** (issue 144, set by the hub for rust-analyzer): the broker offers the server the registration of its file
  watchers and tells it of the `watch` extensions alone; without it a server whose setting says the client watches keeps
  its own watcher (rust-analyzer does), and reads every file of its root as it changes.

- **A view is hard links**: never open one of its files for writing, which writes the served checkout's. Take the file away and
  put another in its place (`View::opened`, `View::again`). **And never past a link**: ask `View::own` of a path before anything
  under it is removed or made, since a link above it leads out of the view (review r3 found one that deleted there).
- **Everything in `State` is in the root's paths.** A view's are turned at the edges alone: `State::theirs` on the way to the
  server, `read_server` on the way back.

## Traps

- ty looks for a module in no folder it was not told of: say a new folder before its file (`watch`, `client_changed`).
- TypeScript's server runs `npm install` by itself unless `js/ts.tsserver.automaticTypeAcquisition.enabled` is false
  (`packages`); a test or a probe of it outside the broker wants a stub `npm` first on its `PATH`.

- ty, TypeScript 7 and pyright watch files only through a client that offers to: `watch` in their config makes the
  broker tell them. rust-analyzer watches for itself (`files.watcher = "server"`).
- rustup's `rust-analyzer` proxy follows the project's pinned toolchain, which may lack the component: name a
  toolchain's own binary.
