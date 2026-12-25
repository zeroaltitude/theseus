# Language servers as an outside resource (issues 143, 144, 145, 154)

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
- it ends when the server ends, so the service manager starts the two again together;
- where its file says `[rest]` (issue 159), it ends a server nobody has asked for a while and starts it again small, when the
  machine is short of memory: the socket and the client stay, what is asked meanwhile waits, the client's documents are opened in
  the new one at the versions the old one had, and once there is room the broker asks the last references question itself.
  Off until the next question was the other way: it saves 0.8 GB more, answers no faster, and would be one more state in which
  nothing answers.

Every setting is in one file per service, and the hash of what the server was started with is in its status.

**2. The connection** (`crates/theseus-core/src/lsp`). `[lsp.servers.<name>]` gives `extensions`, `root`, `connect` and
`mirrors`, and nothing about how a server runs. The first code tool or edit that needs a server connects; the connection
is kept; one that drops is made again once, at the next call. A server that is not there fails the call in one line, and
that answer is kept for a minute, so a missing service costs one try and not one a call, and one started later is used
with no restart of Theseus. A server still loading its project is asked anyway, and its answers say that they may be
partial.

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
- **Every language, by the way its server needs** (issue 154). A laid-over text is the agent's own, and a TypeScript or
  Python server follows its imports to any file the service may read, whose words a hover would then show. Build 268's
  review (r1, S1) kept those two out for that reason. The owner has since said (2026-12-22) that the operator's own
  environment is trusted, so they are laid over too. What still holds, because it costs nothing: a service cannot read
  the keys, the credentials or Theseus's own state at all (its unit's `InaccessiblePaths`), only plain paths are ever
  carried across, and every place an answer names goes through the session's read rule. rust-analyzer takes an open
  document for a file; ty and TypeScript's server do not in every case, so theirs are laid over a *view* (below).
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
- **What is never laid over.** For Rust: a manifest or lock file (its change makes the server reload the workspace), cargo's or
  rust-analyzer's own config (a `rust-analyzer.toml` overrides the server's settings: measured), a build script (by name, or
  as a manifest names it), any file of a proc-macro crate (as the served manifests say), a new file where Cargo would see a
  new target. For Python and TypeScript: a lock file, since what is installed is the served checkout's; their settings
  (`pyproject.toml`, `ty.toml`, `tsconfig.json`, `package.json`) and a TypeScript project's JSON files are laid over like any
  other (measured: both servers take them up at once). Every answer names the changed files it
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
a type error laid over: 2.7 s. So two sessions asking in turn from two checkouts pay 4 to 17 s each (below), and one session pays it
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

## Python and TypeScript (issue 154)

What was measured for rust-analyzer does not hold for ty (1.5.0) and TypeScript's own server (7.1), so each was measured
again, with the broker's capabilities, on toy projects and on large ones:

| | rust-analyzer | ty | TypeScript 7 |
|---|---|---|---|
| a changed file as an open document | taken up, 13 s | at once, at its importers too | at once, at its importers too |
| put back by a change / by a close | right / wrong for a moment | right / right, at once | right / right, at once |
| **an added file, open but not on disk** | taken where a `mod` names it | **never resolved by an importer** | resolved at once |
| **a removed file, emptied** | a module with nothing in it | the same, and it still stands before what replaced it | the same: `a.ts` before `a.tsx` or `a/index.ts` |
| a new folder on disk | seen | **only when the folder itself is said**, not its file alone | seen |
| settings changed (open document or file) | a reload | at once | at once |
| diagnostics | pulled, and pushed after a check | pulled only | pulled only |
| what "references" covers | the workspace | every file the project's `include` names | **only the projects with a file open**, and no test outside a `tsconfig.json` |
| memory | 5.5 to 12 GB | 0.4 GB for 5,000 files | 0.3 GB (the cockpit), 0.95 GB (a 2,400-file application) |

Four things follow, and each is a wrong answer it prevents:

- **A view** (`theseus-lspd`'s `view = true`, `crates/theseus-lspd/src/view.rs`). The server reads a tree of the broker's own
  in place of its root: the checkout's folders, its files as hard links, what git ignores as links. A document that the
  daemon opens where the root has no file is a file there, and one it says is gone (`theseusLspd/gone`) is not, each said to
  the server as a change on disk, folders first. So an added module resolves, and a module that became a package (or
  `a.ts` that became `a.tsx`) is not hidden by its own ghost. No link is written through or removed past, the served checkout is never
  touched, one broker has a view (a lock beside it) for as long as it lives, everything goes back when the client leaves, and the paths are turned both ways, in the server's words too, so
  nothing outside the broker knows of the view. It is made in a quarter of a second for 10,000 files. The daemon lays a Python or
  TypeScript checkout over a broker with a view alone (`Hello::view`); over an older one the byte-identical rule stands.
- **The project's packages** (`crates/theseus-lspd/src/packages.rs`). A fresh git worktree has no `.venv` and no
  `node_modules`: ty then called 180 imports in 30 files of a large workspace unresolved, 115 of them the project's own.
  The broker takes the environment ty's configuration names, if it is there; else it looks in the root, then above it to the checkout's top, then in the main checkout, which git's own files
  name. For ty it is a setting (`environment.python`), with the worktree's own workspace members before the main checkout's
  copies of them (`environment.root`). TypeScript has no such setting, so its `node_modules` are linked into a view, a
  workspace's own packages leading back to the worktree's. Measured on the same workspace: 180 false errors became 0, and in its
  web application 304 in source files became 1. The broker says what it found, and health shows it.
- **An edit is not blamed for the machine** (`crates/theseus-core/src/lsp/lang.rs`). Where the packages are not the checkout's
  own, an import of a package that is not among them is taken out of the errors and said in one line with its name
  (`[2 more not counted as errors (not found: numpy); packages missing here: ...]`), so a mistyped import is still
  seen; once a file, until it changes. In TypeScript, so are the names no package of types declares, by name, and JSX with
  no element types, by line. What only may follow from a missing module (`implicitly any`, a component's missing
  children) stays an error, and the line says that it may be neither. A type that does not fit is always an error, and so
  is an import of the project's own module: in Python one its folders hold, or held at the last commit or in the served
  checkout (a module just deleted); in TypeScript a relative one, one that no `package.json` above the file names (an alias
  of its own folders, a package it never asked for), or one that a `tsconfig.json` maps to its own folders. A TypeScript
  file in no `tsconfig.json`'s project (the server is asked, `custom/projectInfo`) is judged the same way, since it is
  checked without its project's names and options. In a project with its own packages every error is told.
- **TypeScript's uses** (`crates/theseus-core/src/lsp/uses.rs`). Before a question about uses, implementations or callers, the
  checkout's files that hold the name are opened, one of each project first and 48 at most, so that their projects are
  loaded. The answer's text mentions show what is beyond that.

Two more, found while measuring:

- TypeScript's server runs `npm install @types/...` by itself for a package that brings no types, and so tells npm's
  registry which packages the project uses. The broker turns that off for every TypeScript server.
- A project's own `[tool.ty.src] include` leaves files out of ty's checks, and ty answers "no errors" for a file it never
  read. The broker has ty see every file; which rules apply stays the project's choice.

**Through the hub** the server reads the real files, so there is nothing to lay over; what matters there is the packages, and
the root. One server serves a whole uv, npm, yarn or pnpm workspace, and a checkout with no project file at all, where
each package or folder used to get its own and none knew the others' uses. An edit starts a Python or TypeScript server
too, not only a question: it runs nothing of a project's and is up in milliseconds. A Rust one still starts at a question.

**Everywhere Rust is special**, and what became of it:

| where | before | now |
|---|---|---|
| a checkout's changed files (`overlay`, `mirror`) | Rust only | all three |
| files never given to a server | one list for every language | each language's own (`lang`) |
| build scripts, macro crates, new targets | Rust | Rust's alone: only Cargo builds them for its server |
| the hub's refusal of a workspace whose files name programs | Rust | Rust's alone: ty and TypeScript run nothing a project names |
| errors after an edit | all, late or with the edit | all; package errors told apart |
| an edit starts a hub's server | no | Python and TypeScript yes; Rust at a question |
| a workspace's root | Cargo workspaces | uv, npm, yarn and pnpm workspaces too |
| the coding place (`coding`: which commands build or test) | cargo, and plain `pytest`, `tsc`, ... | also through `uv run`, `npx`, `pnpm exec`, `poetry run`, ... and `ty`, `pyright`, `eslint`, `playwright`, ... |
| which references are tests | file names of all three, inline `mod tests` | also `conftest.py`, `*.cy.*`, `*.e2e.*`; inline modules are Rust's alone |
| symbol names, doc comments and decorators | all three | unchanged |
| pointers on grep and read, symbols in grep's rows | any language whose server is ready | unchanged |
| loading the code tools | by the question's words, or a code file edited or built, in any language | unchanged |
| what a self build is told of the code tools | "it knows main, not your changes" | what is true, for the three |
| renames | the served checkout's own files | unchanged, for all three |

## The rule where nothing is laid over (267's mirror rule)

A mirror that is no git checkout, a checkout too far from main, or a Python or TypeScript one whose broker has no view, keeps the rule that never lets the server answer about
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
until it restarts; an absence, the hub's own included, is kept for a minute, and the next call after it asks again.

- The workspace root is found as its build tool would: the outermost `Cargo.toml` with `[workspace]`, else the nearest
  `Cargo.toml` (none: no server); the outermost uv workspace, else the nearest `pyproject.toml`, `ty.toml`, `setup.py` or
  `setup.cfg`; the outermost npm, yarn or pnpm workspace, else the nearest `tsconfig.json` or `package.json`; for those two,
  the file's git checkout when there is none, else its own folder.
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
- **A dependency's source is not the hub's to serve.** A file of a crate cargo downloaded, of a git dependency's checkout,
  or of the standard library (where `lsp.definition` often leads) is asked of the server of a project whose `Cargo.lock`
  lists it, one connected to first. It was asked of the hub as a workspace of its own, which refused it, and the call
  failed. With no known project that lists it, the call says so and the hub is not asked.

## On anyone's machine: `theseus lsp setup` (issue 161)

Until build 282 the hub was set up by hand, from a page of commands and an example with one machine's paths. What was decided:

- **The broker's program does it**, and `theseus lsp` execs it: the code that checks the settings before they are written is the code that will
  read them, and the CLI stays a thin client. (Linked into the CLI, the broker cost it 2.6 MB; the size check allows 1.)
- **It writes plain settings files and keeps a list of what it wrote** (`sha256sum`'s form). A file is its own only while it is on the list and as
  written; everything else is the person's. No marker in a file, since a copy of a marked file would be marked.
- **Theseus's settings file is not written.** The `[lsp]` lines go in the state folder and are read where the settings say nothing, so there is
  nothing to merge, and a scratch daemon with another state folder never finds the machine's hub. That folder, the services' settings and their
  program are on the floor: a command in them runs outside a job's walls.
- **The clone of Theseus's own code is never deleted by it**, only named: whether git holds work in it is a question with too many answers.
- **The hub follows its file and its program without a restart**, because a restart stops every warm server, and because Theseus remembers an absent
  hub (for a minute; until it restarted itself, when this was decided). Where a rule gets stricter (a folder no longer served, `never` grown), the
  servers under the old one are stopped.
- **The root helper still installs four programs.** A fifth would be refused by every helper that is installed already.
- **A language is an entry in the hub's file**, and Theseus learns its extensions and root files from what the hub writes beside its socket: one place to
  write, no restart, and the daemon has no table of the world's languages.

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

## How long a question may wait (issues 145 and 159)

One function says it, from the server's state: `lsp::Board::may_wait`. There is no list of waits elsewhere.

- **A server that has worked nothing out yet is waited for as one that loads is** (`LATE_WITHIN`), within its code tool's own
  deadline (three request timeouts and 30 s) less one request timeout: 90 s with the defaults. It has worked nothing out when it
  has answered nothing since it was started, since it rested (its broker's word: another start), or since what is laid over it
  changed.
- **The first question about the whole project** (every use of a name, every caller, a rename) is waited for as long, whatever
  small questions were answered before it: a hover reads one place, and says nothing of how long the other takes. After a start
  or a rest it took 54 to 61 s on this repository with ten cores, 67 s on a cloud machine.
- **Every other question has the request timeout** (30 s). So has the next one after a question that got no answer in the longer
  time: a server that hangs costs that wait once.
- **The bound is asked for again when it has passed.** A server that rested while a question was under way is another one, and the
  question, which the broker hands to it, waits for that one's answer.

An edit's report has a bound of its own (`call_within`), since a turn goes on without it.

## What a change of checkout costs (issue 162)

Measured on this repository by what changed between two askings of the same question (every use of `narrative::count`, 195 of
them; rust-analyzer 1.98.1, 32 cores, warmed):

| what changed | the next answer |
|---|---|
| nothing, or the same text sent again | 0.4 s |
| a comment, or a line in a body, in any file | 4 to 5 s |
| a new name in a small crate nothing depends on | 4 s |
| a new name in `theseus-protocol` | 8 to 11 s |
| a new name in `theseus-core`, or one taken out | 17 s |
| a new name in each of twenty files of `theseus-core` at once | 17 s |

So the time is the server's own, in two parts. After any change it goes over everything it knows to see what still holds (4 s);
and where a name came or went it works out the names of that crate, and of what builds on it, again. `theseus-core` is one crate
of over eight hundred thousand lines, its tests among them, on one thread. The number of files does not matter, nor does the compiler much (a fifth
more with cargo on every core). What is ours is not to send a change that is none, which we do not: a set that stays laid over
costs nothing, and a whole set is changed in one step. A smaller `theseus-core` would make it cheaper; nothing in the broker or
the daemon can.

## Errors that come late

A pending report rides on the session's next result, whatever its tool, past that result's own cap. An edit of the same
file no longer throws it away: the newer edit's report takes its place when it comes with the edit, and otherwise the older one is
said, as one of an earlier text. A first edit on a server that is still loading waits, in the background, for as long as
the load takes (ten minutes at most). No edit waits for a check after a save unless the service's file names one.

A server that has not answered in time has said nothing: the edit's block says its errors are not known, never "no errors"
or "fixed", and the next report is told against the last one the server did give. An "unchanged" answer means the list the
question named, even when the server asked for a refresh meanwhile, as ty does after a watched change.

## Left as it was

Every code tool's name and arguments, the read rule, the pointers on grep and read (they still ask only a server already
connected to), and `code.replace`'s judging.
