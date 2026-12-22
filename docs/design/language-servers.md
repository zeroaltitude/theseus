# Language servers as an outside resource (issues 143, 144, 145)

A language server is slow to become useful and quick once it is: 25 to 146 seconds and several gigabytes for
rust-analyzer on this repository, then milliseconds an answer. Theseus used to start its own, so each restart, each
memory guard and each self build paid that again, and the server was rarely there when a question came. Now a server is
a service of the machine's, and Theseus connects to it.

## The three parts

**1. The broker, `theseus-lspd`** (`crates/theseus-lspd`). A language server takes one client and one opening handshake
for its whole life, so something must hold it while Theseus restarts. One broker process holds one server for one
project root:

- it starts the server, does the handshake, and only then opens its socket (0600, in a directory of 0700): a missing
  socket means "not there";
- it takes one client at a time, answers its `initialize` from the one it did, and refuses a client that names another
  root; a second client gets one error;
- request ids and document versions are its own, so two clients in turn never meet in the server; when a client goes, its
  requests are cancelled and its open documents closed;
- it answers the server's own questions from its config file, client or none, and never passes a client's settings;
- it ends when the server ends, so the service manager starts the two again together.

Every setting is in one file per service, and the hash of what the server was started with is in its status.

**2. The connection** (`crates/theseus-core/src/lsp`). `[lsp.servers.<name>]` gives `extensions`, `root`, `connect` and
`mirrors`, and nothing about how a server runs. The first code tool or edit that needs a server connects; the connection
is kept; one that drops is made again once, at the next call. A server that is not there fails the call in one line, and
that answer is kept until Theseus restarts, so a missing service costs one try and not one a call. A server still loading
its project is asked anyway, and its answers say that they may be partial.

**3. The service** (`deploy/lsp`, [`docs/lsp-service.md`](../lsp-service.md)). A systemd user template unit, a config
file per server, a memory limit per instance, and a script that keeps the served checkout at main.

## Every checkout of a served repository (issue 144)

A lane, a worktree, a self build's tree or the owner's working checkout is main plus its own changes, and those changes
are exactly the files a session is working on. Build 267 refused them. Now one warm server answers for every checkout,
its changed files included:

- **Which checkouts.** A git working tree is a checkout of a served repository when its object store holds the served
  checkout's first commit (the parentless commit its history begins with). Worktrees share one store, a clone or a self
  build's tree copies it, whatever their remotes are called or spelled; an unrelated repository never holds that commit.
  The origin URL is not robust (the served clone's is GitHub's, a lane's is the hub repository's spelling, a self tree may
  have none), and "the served HEAD is an ancestor" needs a commit a lane may not have fetched yet. `mirrors` is optional:
  an explicit list still works, and a mirror that is no git checkout keeps the 267 rule below. Read natively
  (`theseus_tools::worktree`, gitoxide): Theseus runs no `git` in a tree an agent writes, whose config could name a program.
- **Rust servers alone.** A laid-over text is the agent's own, and a TypeScript or Python server follows its imports to
  any file the service may read, whose words a hover would then show (review r1, S1). rust-analyzer reads nothing outside
  its source roots. So the other servers keep the 267 rule below for other checkouts.
- **What differs.** Both working trees are listed by blob id: the index's where git's own stat shortcut holds, the bytes
  hashed where not (a cache keyed by path and stat), and untracked files that no ignore file names. No shared commit is
  needed, and a fresh lane costs two stat walks. An index is a file anyone who writes the tree can write, and gitoxide
  does not check its paths: an entry that is not plain names (a `..`, an absolute path, a `.git`) is never read.
- **Laid over for the question.** The checkout's text of each changed file is sent as an open document at the served
  path (an added file opened where the server has none: rust-analyzer then takes it as a module where a `mod` in another
  open document names it, measured; a removed file as an empty text). The question is asked at the served path, and every
  place the answer names is shown at the checkout's path: a changed file because the server holds its text, an unchanged
  one because it is the same. The read rule is applied to the checkout's path.
- **One set at a time, per server.** Each connection has a gate: a question holds it for reading while what is laid over
  is what it needs; another set waits for every reader, is laid over (the files that leave put back), and then read. Two
  checkouts' questions never see each other's files, and a question about the served checkout itself (or by `lsp.diagnostics`
  with no path) has main laid back first. A set stays after its question, so the next one from the same checkout is warm.
  The broker is unchanged: it stays generic, and the daemon is the one client that knows which set is whose.
- **Put back by a change, never a close.** Each document is given its file's text again and left open. Measured on
  rust-analyzer 1.98.1: after a `didClose` alone it answered 0 of 185 references for a moment, since it drops a closed file
  until it reads it again; and closing an added file (a removed file, a change of the workspace's shape) did the same. So an
  added file is emptied and kept open, a tombstone no module names.
- **What is never laid over.** A manifest or lock file (its change makes the server reload the workspace), cargo's or
  rust-analyzer's own config (a `rust-analyzer.toml` overrides the server's settings: measured), a build script (by name, or
  as a manifest names it), any file of a proc-macro crate (as the served manifests say), a new file where Cargo would see a
  new target. Every answer names the changed files it
  could not cover in one line; a question about such a file is refused in one line. Past 200 files or 16 MB a checkout is
  not laid over at all and keeps the 267 rule (answers where a file is the same).
- **Errors after an edit** in such a checkout come the same way: the checkout's changed files laid over (the edited one
  among them), the edited file's diagnostics pulled at the served path within the edit's wait, or late on the next result of
  any tool, within the request timeout (the gate is held while it waits). The 267 line "no error reports in this checkout"
  is gone. Renames stay a served root's alone.

**What it costs** (M1 Max, rust-analyzer 1.98.1 on this repository, references of `narrative::count`, 185 uses): warm,
0.45 s. A change of what is laid over then costs one re-analysis of the changed crates and those that use them: 12.8 to
13.4 s for 1, 5 or 20 files of theseus-core, 17 s for 100, 24.5 s for 300; put back, the same again. The same set asked
again: 0.46 s. Definition, hover and diagnostics right after a change: 1.4, 0.9 and 0.35 s; the diagnostics of a file with
a type error laid over: 2.7 s. So two sessions asking in turn from two checkouts pay about 13 s each, and one session pays it
once per change of its files. Memory: 5.5 GB after the warm-up, 11.6 GB after 16 changes of set; the example 8G limit will
restart the service under this use (docs/lsp-service.md).

**Nothing of a checkout's code is run** (issue 143's self-build line, through all of the above). Build scripts and proc
macros come from the served checkout's own build of reviewed main. Measured: a scratch workspace with a build script and a
proc-macro crate that each leave a mark when run; their overlaid versions (with marks of their own), an overlaid
`Cargo.toml` and a new `src/bin` file sent as open documents, then 105 s of questions: no overlaid mark, and the disk
versions ran once each, at the load, and never again. The hover of the macro's output still showed the disk macro's: an
overlaid macro is not used at all, which is why such files are not laid over. So a self build's tree is served like any
other checkout, and how the service knows what is reviewed is simple: what it builds is only ever its own checkout, which
only `served-checkout.sh` moves, to main.

## The rule where nothing is laid over (267's mirror rule)

A mirror that is no git checkout, or a checkout too far from main, keeps the rule that never lets the server answer about
text it has not read:

1. a **read-only** question about a file under a mirror is asked only if the file is **byte for byte the same** at the
   same relative path in the served checkout; if it is not, one line says so and the server is not asked;
2. it is asked about the served path. **Nothing of the mirror reaches the server**: no path, no text, no open or save;
3. each file the answer names is shown at the mirror's path **only if it is the same there too**; the rest are counted
   and named as changed in this checkout, for a grep;
4. the session's read rule is applied to the mirror's path, as to every file a server names;
5. a path is in a checkout only as it resolves, and is carried across only when it is made of plain names and lands
   exactly where it says: a `..` or a link that leads anywhere else is refused.

What the rule cannot give: a use written only in the mirror. Every mirrored answer says it came from the served checkout,
and `lsp.references`' text search runs over the mirror itself.

Under that rule an edit says once, for that file, that it gets no error reports, and `lsp.diagnostics` is main's where the
file is the same. `code.replace` asks only where a symbol is, so it works on a file that is still the same; after it, the
file is not.

## The hub (issue 144)

A workspace no configured service covers (another project in `~/projects`, say) gets a server at its first code question,
from `theseus-lspd --hub`, a service of the machine's. Theseus asks the hub at `[lsp] hub` for (language, workspace root),
only when no entry, mirror or recognised checkout covers the file; the hub checks its own file (which folders it serves;
never keys, Theseus's state or system folders), starts a broker for that root as a transient unit of the user's service
manager with its language's memory limit if none runs, and answers with the broker's socket. A refusal is kept by Theseus
until it restarts, as an absence is.

- The workspace root is found as its build tool would: the outermost `Cargo.toml` with `[workspace]`, else the nearest
  `Cargo.toml` (none: no server); the nearest `pyproject.toml`, `setup.py` or `setup.cfg`; the nearest `tsconfig.json` or
  `package.json`; for those two, the file's own folder when there is none.
- Its rust-analyzer runs nothing of the workspace's own (review r1, B2, measured on a hostile workspace): build scripts,
  proc macros and the check after a save are off, and the hub refuses a file that does not say so (rust-analyzer's default is
  on); cargo's own load would run a workspace config's `rustc` and wrapper, so the broker's environment names the
  toolchain's (`RUSTC`, an empty `RUSTC_WRAPPER`, no `RUSTFLAGS`, offline), which no config file overrides; a
  `rust-analyzer.toml` in the workspace overrides the client's settings (its build script ran), and a `rust-project.json`
  names a sysroot whose `rustc` it runs, so a workspace with either (anywhere in it), or with a `.cargo/config` or a
  `rust-toolchain` file from its root up to the folder it is served under, is refused; the server's file watchers are the
  broker's to register (`watch_offered`), and the broker tells it of `.rs` files alone, so a file written later is not read
  until a restart, whose admission refuses it, and the hub's look stops a server whose workspace gained one. **What remains:** such a file placed
  in the moment between the hub's check and the server's load is read by that load. Answers about what a macro makes are
  missing there, not run.
- Its budget is the sum of its brokers' limits; a start that would pass it stops the longest idle first, and is refused if
  that is not enough. A broker no request reached for `idle_secs` is stopped, and the next question starts it again (Theseus
  asks the hub once more after a dropped connection). It stops only what it started, never `theseus-lsp@<name>`.
- Its socket's directory is hidden from jobs, as the services' are: a job that reached it could have a server started for
  any folder it serves. Health lists the hub and each server it was asked for.
- **What a broker may not see** (issue 145). 1.1.0 put every folder the hub never serves on each broker unit's
  `InaccessiblePaths`, the broker binary's own folder (`~/.local/lib/theseus-lsp`) among them, so no broker could start
  (203/EXEC; its end-to-end test ran the hub's own children, which hide nothing). Now the keys and Theseus's state are
  hidden always, and a folder the hub never serves is hidden whole unless the broker needs something in it (its binary,
  its config and socket in the hub's directory, its server's binary and toolchain, its `PATH`); then it is hidden entry by
  entry, the entry that leads to what is needed left whole, one level down (a toolchain's binary needs its siblings). A
  needed path among the keys is refused at load. Measured on this machine's systemd 249 with transient units: 1.1.0's list
  ends `theseus-lspd --version` with 203; the new one runs the broker, rust-analyzer, ty and tsc, and from inside, the
  keys, `~/.config`, the served checkouts and `/etc/theseus` are unreadable.
- **The walls are enforced only in a user namespace.** A user manager skips `InaccessiblePaths` without `PrivateUsers=yes`
  and says nothing (systemd 249): the hub's own unit hid nothing, and `~/.aws` was readable to it. Its unit now has
  `PrivateUsers=yes`, as its brokers' units and the configured services' always had. Measured: with it, the hub still starts
  a unit through the user manager, reads its journal and stops units, and `~/.aws` is unreadable to it.
- **A start that fails is said at once** (issue 145): the hub watches its broker (a child's exit; a unit's state every
  250 ms) and answers the ask with `HUB_FAILED`, how it ended (the exit status, or the unit's result) and the first lines of
  its error output or journal, its record gone from the status and the budget. Theseus tells the three apart: a hub it
  cannot reach is absent (health: start its service); a refusal is kept until a restart (health: `refused`, with the hub's
  reason); a broker's failure is that workspace's (health: `failed`, the hub reachable) and is asked for again two minutes
  later. 1.1.0's client waited its 60 s bound and called the hub "not there".

## What the end of confinement means

Theseus used to start servers under its light mask, with a memory cap, in a cgroup, and for a self build in the builder's
own confinement, because a language server runs the project's build scripts and macros. That code is gone, since the
daemon starts no server. In its place:

- **What runs is reviewed code.** A server's build scripts and macros run for the served root alone, and the service
  serves a checkout that only `deploy/lsp/served-checkout.sh` moves, to main. A tree a model writes in reaches a server
  only as the text of its changed files, which the server analyses and never builds or runs (measured, above), and never
  its build scripts, manifests or macro crates. A served root that people or agents edit has the risk of building it; the
  operator's page says so. The hub's servers run no build script and no macro at all.
- **The limits are the unit's**: `MemoryMax=`, no new privileges, and the keys' and Theseus's own directories
  inaccessible (`theseus-lsp@.service`).
- **The server can read more than a session may.** So every file it names goes through the session's read rule in the
  daemon before a byte is read (`lsp/readable.rs`). A configured `root` counts as readable there (issue 144: the served
  checkout is what the servers answer about, and its answers were withheld), for a server's results only: no file tool's
  roots grow with it, and nothing may be written there because of it. So does a working tree the board has recognised as
  a checkout of a served repository, wherever it is (issue 145: a lane in `~/lanes-local` got counts alone, because its
  answers, laid over and right, were all outside the session's roots). **Why this widens nothing a session may read in
  practice:** the rest of the rule still holds for every such path (not on the floor, not under the mask, and an `fs.read`
  of it must run without asking at the gate's policy), and an `fs_read` outside the roots already runs at its own posture,
  so the session could read the same file with that tool, unasked; what changes is that the code tools show it, as the
  file tools would. It is read-only: no file tool's roots, no write, and no policy decision uses it. A hover's and a diagnostic's words are the server's
  own; they can quote any file the service may read under its unit, and a laid-over text can ask about any such file too.
- **Its socket is hidden from jobs.** A job that reached it could ask the server what the job itself may not read. The
  mask gives every job an empty runtime directory, and hides each configured address besides.
- **No call is judged as a program's start any more**, since none starts one: a code tool takes its own posture.

## A first answer's bound (issue 145)

The first request after a connection, and the first after what is laid over a server changed, may wait as a loading
server is waited for (`LATE_WITHIN`), within its code tool's own deadline (three request timeouts and 30 s) less one
request timeout, so the board's own words come before the tool's: 90 s with the defaults, not `request_timeout_secs`
(30 s). The server is then reading what changed. The live test's first answers came at 31 s (cancelled; after the served
checkout moved 22 commits) and 29.2 s (after a service restart). Only that one request has it, whatever it comes to; the
rest are bounded as before. No budget, deadline or ceiling moved.

## Errors that come late

A pending report rides on the session's next result, whatever its tool, past that result's own cap. An edit of the same
file no longer throws it away: the newer edit's report takes its place when it comes with the edit, and otherwise the older one is
said, as one of an earlier text. A first edit on a server that is still loading waits, in the background, for as long as
the load takes (ten minutes at most). No edit waits for a check after a save unless the service's file names one.

## Left as it was

Every code tool's name and arguments, the read rule, the pointers on grep and read (they still ask only a server already
connected to), and `code.replace`'s judging.
