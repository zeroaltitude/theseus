# Running the language servers

Theseus's code tools (`code_read`, `lsp_references`, the errors after an edit, ...) ask a language server. Theseus starts
none. Each one is a service of the machine's: a language server on one project, held warm by `theseus-lspd` behind a unix
socket, across every restart of Theseus. This page sets one up. Why it is built so:
[`design/language-servers.md`](design/language-servers.md).

The files named here are in [`deploy/lsp/`](../deploy/lsp). Everything runs as your own user; nothing needs root.

## Once per machine

```bash
mkdir -p ~/.local/lib/theseus-lsp ~/.config/theseus-lsp ~/.config/systemd/user ~/.local/share/theseus-lsp/served
# The broker, from a release build (scripts/build.sh builds it; no install of Theseus copies it).
install -m 755 target/release/theseus-lspd ~/.local/lib/theseus-lsp/theseus-lspd
install -m 755 deploy/lsp/served-checkout.sh ~/.local/lib/theseus-lsp/
cp deploy/lsp/theseus-lsp@.service deploy/lsp/theseus-lsp-served@.service deploy/lsp/theseus-lsp-served@.timer \
   ~/.config/systemd/user/
systemctl --user daemon-reload
loginctl enable-linger "$USER"      # so user services start at boot, with nobody logged in
```

**The broker lives there, and not beside `theseusd`,** because an install of Theseus replaces that folder, and replacing
the broker means restarting the services and losing their warmth. Copy it again only when the broker itself changed: it
has a version of its own, now **1.5.0** (1.1.0 added the hub, below; 1.2.0 mended it; 1.3.0 serves Python and TypeScript as
well as Rust: views, a worktree's packages, no `npm install` of the server's own; 1.4.0 has an idle server give its memory
back, below, and an older one refuses a file that says `[rest]`; 1.5.0 rests in seconds and answers its status meanwhile). Compare `theseus-lspd --version` of a new build with the `version` a running one
gives (below); if they are the same, leave it.

## The served checkout

A server answers for the checkout it was started on, and for every other checkout of the same repository: a lane, a
worktree, a self build's tree. Theseus knows them by git (a working tree that holds the served checkout's first commit),
with no config, and lays each one's changed files over the server for its question (`design/language-servers.md`). So
give it a checkout nobody edits, kept at main:

```bash
git clone --single-branch --branch main https://github.com/zeroaltitude/theseus.git \
  ~/.local/share/theseus-lsp/served/theseus
systemctl --user enable --now theseus-lsp-served@theseus.timer    # every 5 minutes: fetch, move to origin/main
```

The script never forces: a checkout that holds an edit or a commit of its own is left as it is, and the unit's log says
so. **Serve only code you have reviewed**: rust-analyzer runs the project's build scripts and macros.

## One service

A config file, a memory limit, and the unit:

```bash
cp deploy/lsp/rust-theseus.toml ~/.config/theseus-lsp/
theseus-lspd() { ~/.local/lib/theseus-lsp/theseus-lspd "$@"; }
theseus-lspd --config ~/.config/theseus-lsp/rust-theseus.toml --check     # reads the file, says what it would serve
mkdir -p ~/.config/systemd/user/theseus-lsp@rust-theseus.service.d
cp deploy/lsp/memory.conf ~/.config/systemd/user/theseus-lsp@rust-theseus.service.d/
systemctl --user daemon-reload
systemctl --user enable --now theseus-lsp@rust-theseus
```

`py-theseus.toml` (ty) and `ts-theseus.toml` (TypeScript 7) are the same, with `MemoryMax=1G` in their drop-ins. The
service's name is the file's; its socket is `$XDG_RUNTIME_DIR/theseus-lsp/<name>.sock`.

The file's keys: `command`, `root` and `languages` are required. `ready = "status"` for rust-analyzer, which says when it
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

## Tell Theseus

In its config (then restart it):

```toml
[lsp]
enabled = true

[lsp.servers.rust-theseus]
extensions = ["rs"]
root = "~/.local/share/theseus-lsp/served/theseus"
connect = "/run/user/1000/theseus-lsp/rust-theseus.sock"
```

Every git checkout of the same repository is then served too, its edits included. `mirrors = [...]` still names more
folders by hand (a copy that is no git checkout is answered only where a file is the same as main).

Install the build that knows `root`, `connect` and `mirrors` first: an older one refuses the file. The keys that told
Theseus how to run a server itself (`command`, `start_on_edit`, `max_servers`, ...) are read, named in a warning, and
ignored.

## Is it well?

```bash
theseus health | grep lsp:                            # each server: ready, still loading, absent since when, not asked yet
theseus-lspd --config ~/.config/theseus-lsp/rust-theseus.toml --status   # version, ready, since when, requests, memory
systemctl --user status theseus-lsp@rust-theseus
journalctl --user -u theseus-lsp@rust-theseus -n 50   # the broker's and the server's own words
```

- **Absent**: Theseus asked, and nothing answered. It does not ask again until it restarts. Start the service, then
  restart Theseus.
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

## Every other workspace: the hub

A workspace no service covers (`~/projects/game`, say) gets a server at its first code question from the hub, which starts
a broker for it and stops it when it idles. Theseus starts nothing; it asks the hub.

```bash
cp deploy/lsp/hub/hub.toml ~/.config/theseus-lsp/hub.toml      # which folders, the budget, the idle time, each language
cp deploy/lsp/theseus-lsp-hub.service ~/.config/systemd/user/
~/.local/lib/theseus-lsp/theseus-lspd --hub --config ~/.config/theseus-lsp/hub.toml --check
systemctl --user daemon-reload
systemctl --user enable --now theseus-lsp-hub
```

and in Theseus's config, then restart it:

```toml
[lsp]
hub = "/run/user/1000/theseus-lsp/hub.sock"
```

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
- **"not a folder this hub serves"**: said once, and kept until Theseus restarts; health shows it `refused` with the hub's
  reason.
- **A server that does not start** (its binary missing, say): the hub says so at once, with its unit's end and the first
  lines of its journal, and forgets it; the question gets those words, health shows that workspace `failed` (the hub stays
  reachable), and Theseus asks the hub for it again two minutes later.

## Memory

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
and `keep_free_mib` then do not matter, and without `warm_mib` it stays small until it is asked. Without `[rest]` a server is
held for good, as before. The two others stay on: ty and TypeScript 7 hold less than what rests here. The hub's servers are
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

- A change of the config file: `systemctl --user restart theseus-lsp@<name>`.
- Stop for good: `systemctl --user disable --now theseus-lsp@<name>`, and remove its entry from Theseus's config.
