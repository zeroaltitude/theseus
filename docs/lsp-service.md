# Language servers

Theseus's code tools (`code_read`, `lsp_references`, the errors after an edit, ...) ask a language server: who uses this,
where does it come from, what does this edit break. Without one they are off, and Theseus reads and greps as before.
Theseus starts none itself: they are services of your own user, and it connects to them. Why it is built so:
[`design/language-servers.md`](design/language-servers.md).

## One command

```bash
theseus lsp setup
```

It looks at the machine, says which servers you have and how to get the ones you lack, asks which folders hold your projects,
shows what it will write, and does it on your yes; then it asks one question about a project of yours, to see that it works.
`theseus init` offers it. It installs no server itself, runs nothing as root, and never writes Theseus's settings file.

| language | server | how to get it |
|---|---|---|
| Rust | rust-analyzer, a rustup toolchain's own | `rustup component add rust-analyzer rust-src` |
| Python | ty | `uv tool install ty` |
| TypeScript and JavaScript | `tsc` 7 or later, and Node 20 or later to run it | `npm install --prefix ~/.local/share/theseus-lsp/typescript typescript@7` |

Get another one later and run setup again: it is added, and nothing that runs is stopped.

`--folder DIR` names a folder (again for each more). It needs Linux with your user's systemd (`systemctl --user`), as Theseus's own service does; for the servers to run while
nobody is logged in, `loginctl enable-linger "$USER"`, which Theseus's setup has done.

### Without questions, or by the agent you already have

```bash
theseus lsp setup --plan          # each step, and whether it is done, to do, or yours; changes nothing
theseus lsp setup --plan --json   # the same for a program to read
theseus lsp setup --apply ID      # do that plan and ask nothing
```

`--apply` takes the id the plan was shown with, and does nothing when what it was made from has changed since. The same flags go with `--remove`
and `--folder`. A step that is **yours** is never done for you: getting a language's server, the always-on servers for Theseus's own code (they
cost memory all day), a restart of Theseus. The plan has the words to pass on, the command you run, and how to see that it is done. With no
terminal and none of these flags the plan is shown and nothing is done.

### What it writes

| file | what it is |
|---|---|
| `~/.config/theseus-lsp/hub.toml` | the settings: which folders, how much memory, each language's server |
| `~/.config/systemd/user/theseus-lsp-hub.service` | the service: the hub, which starts a server for a project at its first question and stops it when nobody asks |
| `~/.local/lib/theseus-lsp/theseus-lspd` | the program it runs, a copy of the one beside `theseus`: an install of Theseus replaces that folder, and a warm server is not to be lost for it |
| `~/.theseus/lsp/lsp.toml` | the `[lsp]` lines that tell Theseus where the hub is; read only while Theseus's own settings have no `[lsp]` |
| `~/.theseus/lsp/setup.sums` | what the command wrote, in `sha256sum`'s own form |

**A file is the command's only while it is on that list and exactly as it was written.** One you made or changed is yours: it is
never written again and never removed; the command says what it would add, and you put it in. So a hub you set up by hand is
recognised and left alone.

`theseus lsp setup --remove` stops the servers and takes the files away. What is yours stays, and is named. A service you changed is not stopped,
and while it stands nothing is taken away. A setup or a removal that fails at some step puts back what it did before it.

**An update of Theseus** brings the program with it: `scripts/setup.sh` puts the new one in place, and so does Theseus at its start
after it installed itself (`theseus lsp update` is the command they run). Servers that are warm go on. The hub becomes the new
program by itself once none runs, in the same process and on the same socket, so no question goes unanswered.

### By `[lsp]` in Theseus's settings

Whatever Theseus's settings say of `[lsp]` goes before the command's file: `enabled = false` turns the tools off, and your own
lines take its place.

```toml
[lsp]
enabled = true
hub = "/run/user/1000/theseus-lsp/hub.sock"

[lsp.servers.mine]                 # a service of your own, below
extensions = ["rs"]
root = "~/served/mine"
connect = "/run/user/1000/theseus-lsp/mine.sock"
```

Every git checkout of the same repository as a service's `root` is served too, its edits included. `mirrors = [...]` names more folders
by hand (a copy that is no git checkout is answered only where a file is the same).

## Another language

Any server that speaks LSP over its input and output can be added: a table at the end of `hub.toml`. Go, for example, whose server
is got with `go install golang.org/x/tools/gopls@latest`:

```toml
[languages.go]
command = ["~/go/bin/gopls"]
extensions = ["go"]
root_files = ["go.work", "go.mod"]   # what marks a project: the nearest folder with the first of them, else with the second, ...

[languages.go.env]
PATH = "/usr/local/go/bin:/usr/bin:/bin"   # gopls runs go
GOTOOLCHAIN = "local"                      # a project cannot have it fetch another Go
GOPROXY = "off"                            # nor packages: `go mod download` in the project gets them
```

The hub goes by it within half a minute, and neither it nor Theseus needs a restart. `memory_max_mib` is 2048 where it is not said, and
`watch` (the files the server is told of when they change) the extensions of the files above. A file LSP has no name for is opened under the
table's name, or under the first of its `languages`. **A server of your own choosing runs what it likes on your projects**, as it does in
your editor: the keys and Theseus's own files are hidden from it, the network is not closed.

## Is it well?

```bash
theseus health | grep lsp:                            # each server: ready, still loading, absent since when, not asked yet
systemctl --user status theseus-lsp-hub
journalctl --user -u theseus-lsp-hub -n 50            # the hub's own words
~/.local/lib/theseus-lsp/theseus-lspd --hub --config ~/.config/theseus-lsp/hub.toml --status   # its servers, when each was last used
~/.local/lib/theseus-lsp/theseus-lspd --config ~/.config/theseus-lsp/NAME.toml --status        # a service of its own: ready, requests, memory
```

- **"off. Code questions about ... would be better with language servers"**: nobody has set any up, and there is code here they know.
- **Absent**: Theseus asked, and nothing answered. Start the service: a call a minute or more after the last try asks
  again, with no restart of Theseus.
- **Not used until Theseus restarts**: the socket's directory was not there and could not be made, so Theseus could not
  hide it from the jobs it runs. The line says why. Put that right, then restart Theseus.
- **Resting**: it was idle and the machine short of memory, so it was started again small (below). It answers; the next answer
  is slow.
- **Still loading**: it answers, and its answers say that they may be partial.
- **"is not the same file as in ..."**: the file differs from the served one in a folder that is no git checkout of it, or
  in a checkout too far from main (over 200 changed files) to lay over. If it is main's, the served checkout is behind:
  `systemctl --user start theseus-lsp-served@theseus`.
- **"is changed in this checkout and is a build script"** (or a manifest, a proc-macro crate's file, or a lock file): a server is
  never given such a file, since it goes by main's. Its answers about the rest of the checkout say which files they could not
  cover.
- **"Its service was started with no view"**: a Python or TypeScript service older than 1.3.0, or without `view = true`.
- **"not counted as errors ...; packages missing here"**: the server cannot find those packages: a worktree with none of its own
  whose main checkout lacks them too, or no environment at all. Install them there (`uv sync`, `npm ci`), then restart the
  server (the hub's: `systemctl --user stop 'theseus-lsp-hub-*'`; the next question starts it).

## The hub, and what its servers may do

- **Its file**: `serves`, the folders whose projects it serves; `never`, folders in them that it does not; `memory_budget_mib`, all its
  servers together; `idle_secs`; and a table for each language. A change is read within half a minute. A server that runs stays as
  it was started; one whose folder or language is no longer served is stopped, and all are when `never` grows. A file that does not read
  is said in the journal, and the last one stays. A `$` in a path is written `$$`, since `$NAME` is a variable. `--check` in place of `--status` above reads a file and says what it would do.
- **What it serves**: a workspace under one of `serves`, never one under the keys, Theseus's state or a system folder. The
  workspace is found from the file as its build tool finds it (the outermost Cargo, uv, npm, yarn or pnpm workspace, else the
  nearest `pyproject.toml`, `tsconfig.json` or `package.json`, else the git checkout).
- **What runs**: its rust-analyzer runs nothing of a workspace's own: no build script, proc macro or check after a save
  (the hub refuses a file that does not say so, and one whose rust-analyzer is not a toolchain's own binary or watches files
  itself), and its cargo and rustc are the toolchain's whatever a workspace's config names. A Rust workspace with a
  `.cargo/config` or a `rust-toolchain` file (up to the folder it is served under), or a `rust-analyzer.toml` or
  `rust-project.json` (anywhere in it) is refused, since those can name programs or turn the rest back on; its server is
  told of `.rs` files alone, so one written later is not read, and the hub's look stops a server whose workspace gained one. A Python or TypeScript server
  reads what its workspace's files import, anywhere its unit may read, and a hover can quote it. Each server is a unit of its own, `theseus-lsp-hub-<language>-<hash>`, with
  its language's `memory_max_mib`; their sum stays within `memory_budget_mib` (the longest idle is stopped to make room); one
  no question reached for `idle_secs` is stopped.
- **What a server may not see** (1.2.0): each broker's unit hides the keys (`~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.config/gh`,
  `~/.config/op`, `~/.docker`, `~/.kube`, `~/.netrc`, `~/.git-credentials`, `~/.npmrc`, `~/.pypirc`, cargo's credentials),
  Theseus's state and `/etc/theseus`, and every folder the hub never serves, except what that broker must read: its own
  binary, its config and socket, its server's binary, toolchain and `PATH`. Such a folder (`~/.local/lib/theseus-lsp`, which
  holds the broker; `~/.local/share/theseus-lsp`, which holds the TypeScript server) is hidden entry by entry, the entry
  that leads to what the broker needs left whole; an entry made after the broker started is not hidden from it. `--check`
  prints each language's list. The units run with `PrivateUsers=yes`, and so does the hub's own: **without it a user
  manager skips `InaccessiblePaths` and says nothing** (systemd 249, measured). The hub still starts and stops its servers'
  units and reads their journal with it. A path a broker needs that is among the keys is refused when the file is read.
- **See it**: `theseus-lspd --hub --config ~/.config/theseus-lsp/hub.toml --status` (its servers, when each was last used);
  `systemctl --user list-units 'theseus-lsp-hub-*'`; `theseus health | grep lsp:` (the hub, and each server it was asked for).
- **"not a folder this hub serves"**: said once, and kept until the hub has read its file again or Theseus restarts; health shows it `refused` with the hub's
  reason.
- **A server that does not start** (its binary missing, say): the hub says so at once, with its unit's end and the first
  lines of its journal, and forgets it; the question gets those words, health shows that workspace `failed` (the hub stays
  reachable), and Theseus asks the hub for it again two minutes later.

## Theseus's own code

The hub does not serve Theseus's own Rust (the repository names its toolchain), and it is large. Where one of your folders holds a checkout of
it, setup offers servers for it that are always on, as a question of its own in your terminal, which `--apply` never answers: a clean clone of the
repository's main in `~/.local/share/theseus-lsp/served/theseus`, which a timer moves every five minutes; `theseus-lsp@rust-theseus`, and
`py-` and `ts-theseus` where you have those servers. They answer for every checkout of the repository: a lane, a worktree, a self build's tree
(`design/language-servers.md`). The Rust one waits until the toolchain the repository names is installed (`rustup toolchain install` in your checkout). **rust-analyzer runs that main's build scripts and macros there**; it is reviewed code, and no other is served so.

The timer's script never forces: a clone that holds an edit or a commit of its own is left as it is, and the unit's log says so. For the types of the
cockpit's packages, `npm ci` in the clone's `cockpit/`. Its files are those of [`deploy/lsp`](../deploy/lsp), fitted to the machine. `--remove`
takes the services and their files away; the clone stays, since there may be work of yours in it, and the command that deletes it is said.

### A service of your own

A project you want held warm for good can have the same: `~/.config/theseus-lsp/NAME.toml`, a limit, the unit of `deploy/lsp`
(`theseus-lsp@.service`), and the lines above in Theseus's settings.

```bash
theseus-lspd() { ~/.local/lib/theseus-lsp/theseus-lspd "$@"; }
theseus-lspd --config ~/.config/theseus-lsp/NAME.toml --check     # reads the file, says what it would serve
mkdir -p ~/.config/systemd/user/theseus-lsp@NAME.service.d
cp deploy/lsp/theseus-lsp@.service ~/.config/systemd/user/
cp deploy/lsp/memory.conf ~/.config/systemd/user/theseus-lsp@NAME.service.d/
systemctl --user daemon-reload
systemctl --user enable --now theseus-lsp@NAME
```

Its keys: `command`, `root` and `languages` are required. `ready = "status"` for rust-analyzer, which says when it
has loaded. `check_token` only for a server that runs a check after a save: naming it makes every edit wait for that
check. `watch` lists the extensions the broker watches for a server that does not watch files itself. `[settings]` is what
the server reads, and `initialize_from` names the section it is started with. `view = true`, for the Python and TypeScript
services, has the server read a tree of the broker's own (hard links, in `~/.cache/theseus-lsp/views/<name>-<hash>`, or
`view_dir`), where another checkout's new files are there and its removed ones are not; without it, a changed Python or
TypeScript file in a lane is refused.

**rust-analyzer's `diagnostics.experimental.enable`**, on in the example, has it report more of rustc's errors by its own
analysis: a call with the wrong arguments, a name or a field that is not there, a missing struct field. Without it Theseus
said "no errors" of an edit that broke a caller (issue 162). On a clean main of this repository it called 170 correct lines
wrong, all of two kinds, so `diagnostics.disabled` turns those two off (E0277, E0282) and none is left. A moved value and a
borrow only the compiler finds; the answers say so.

**A Python or TypeScript project's packages** are looked for at the start, with nothing to configure: a `.venv` or `venv`, or a
`node_modules`, in the project or above it in its checkout; else, in a git worktree, the main checkout's. `--status` and
`theseus health` say so when they are not the project's own. A `.venv` made while the server runs is found at its next
start. What the file's own `[settings]` says goes before what the broker finds.

## Memory

Setup gives all the hub's servers together two fifths of the machine's memory: 3 GB of 8, 6 of 16, 9 of 24, 25 of 64. One Rust server may have
6 GB of that, or half where that is more; TypeScript 3 GB or a quarter; Python 1 GB. A server past its limit is ended and starts again at the
next question.

rust-analyzer on this repository, with its build scripts and macros on, behind the broker (measured on a 10-core machine):

| | warming off (the example) | warming on |
|---|---|---|
| ready after a first start / a later one | 43 s / not measured | 70 s / 28 s |
| memory when ready | 0.8 GB | 8.7 GB |
| after a first question about references | 3.8 GB | 8.9 GB |
| after a search of all the workspace's symbols | 8.3 GB | 11.2 GB |
| after six more names | 8.8 GB | 11.7 GB |
| the first references answer | 31 s, then milliseconds | 3 s, then milliseconds |

ty took 0.4 GB on a workspace of 5,000 files. TypeScript 7 took 0.3 GB on the cockpit and 0.85 to 0.95 GB on an application of
2,400 files with its packages, so its limit in the hub's example is 3 GB; a workspace of several such applications wants
more (`memory_max_mib`, within `memory_budget_mib`).

**8G does not hold rust-analyzer in every use.** Past its `MemoryMax=` the whole service is ended and started again, and
Theseus connects again at the next call; so with warming off it works, and now and then starts over. **With warming on, 8G
ends it before it is ready, every time.** The example is for a machine of 24 GB that also compiles. With more memory:
`MemoryMax=12G` (`systemctl --user edit theseus-lsp@rust-theseus`) held every use measured with warming off, and warming
on (`cachePriming.enable = true`) wants 16G. Theseus waits up to 90 seconds for the first question about a name's uses on a server that was
just started or has rested, since that one takes about a minute; every other question has 30 (`[lsp] request_timeout_secs`).

### What rests, and what stays on

rust-analyzer never gives memory back by itself. `[rest]` in a service's file (broker 1.4.0, issue 159) says when it does:

```toml
[rest]
idle_secs = 1800        # nobody asked it anything for this long,
over_mib = 2500         # it holds more than this,
keep_free_mib = 12000   # and the machine has less than this available: it is started again small.
warm_mib = 5500         # this much more available than that: the broker warms it again, once.
```

The broker ends the server and starts it again; its socket stays, so Theseus never finds it absent. A question that comes
meanwhile waits until the new server has read the project, and is answered. The documents of the checkout that was laid over are
opened in it again. The broker answers its status all the while, and takes a new client (a Theseus that restarted meanwhile).

**A server that is asked to end is not waited for once it has said it is done.** rust-analyzer answers its `shutdown` at once and
then gives its memory back object by object on one thread: 2.9 s for 5.8 GB on a fast machine, over ten on a slower one, with
nothing left to save. So the broker gives it one second after that answer (since 1.5.0), and the system takes the memory back in
a quarter of one. `stop_grace_secs` is for a server that does not answer.
`theseus health` and `--status` say that it rests until somebody asks. Every number but `idle_secs` may be left out: `over_mib`
and `keep_free_mib` then do not matter, and without `warm_mib` it stays small until it is asked. **A file with no `[rest]` rests too** (broker
1.6.0): idle for half an hour, over 2,500 MB, and less than half of the machine's memory available. `rest = false` holds a server for good.
ty and TypeScript 7 stay on: they hold less than what rests here. The hub's servers are
stopped when they idle (`idle_secs` in `hub.toml`).

Why small, and only when memory is wanted (measured on this repository, 10 cores):

| after half an hour of nobody asking | held meanwhile | the first answer about references |
|---|---|---|
| left as it was | 5 to 8 GB | under a second for a name asked before, 12 s for another |
| started again small (`[rest]`) | 0.8 GB | 54 s |
| off until it is asked | nothing | 55 s |
| small, then warmed by the last question (`warm_mib`) | 5.3 GB | 12 s |

Off saves 0.8 GB more and costs a second more, and Theseus would find it absent; small is ready for everything but references at
once. A minute's wait is too much to pay for memory nobody wants, hence `keep_free_mib`.

A machine that had a timer of its own for this (one that restarts an idle service) wants it off: `[rest]` does it.

**Laying a checkout over the server costs memory too.** Each change of what is laid over is one re-analysis (13 s for a
theseus-core file on the 10-core machine; what it depends on is in `design/language-servers.md`); in the measurement rust-analyzer went from 5.5 GB to 11.6 GB over 16 changes.
With 8G the service then ends and starts again more often; 12G holds more of a day's use.

## Stop, change, remove

- All of it: `theseus lsp setup --remove`.
- The hub's file: change it; nothing needs a restart. A service of your own: `systemctl --user restart theseus-lsp@NAME` after a change.
- Off for a while: `systemctl --user stop theseus-lsp-hub`, and `[lsp] enabled = false` in Theseus's settings if it is to offer no code tools.

The broker has a version of its own, now **1.6.0** (1.1.0 added the hub; 1.3.0 Python and TypeScript as well as Rust; 1.4.0 has an idle server give its
memory back; 1.5.0 answers during that, and ends a server that is done at once; 1.6.0 sets itself up, reads the hub's file again when it changed, takes a
new program over in place, and serves any language).
