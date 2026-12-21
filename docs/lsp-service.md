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
has a version of its own, now **1.0.0**. Compare `theseus-lspd --version` of a new build with the `version` a running one
gives (below); if they are the same, leave it.

## The served checkout

A server answers for the checkout it was started on, and for others of the same repository where a file is the same. So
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
the server reads, and `initialize_from` names the section it is started with.

## Tell Theseus

In its config (then restart it):

```toml
[lsp]
enabled = true

[lsp.servers.rust-theseus]
extensions = ["rs"]
root = "~/.local/share/theseus-lsp/served/theseus"
connect = "/run/user/1000/theseus-lsp/rust-theseus.sock"
mirrors = ["~/.theseus/self/trees/*", "~/projects/theseus"]   # other checkouts of the same repository
```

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
- **Still loading**: it answers, and its answers say that they may be partial.
- **"is not the same file as in ..."**: the file differs from the served one. If it is main's, the served checkout is
  behind: `systemctl --user start theseus-lsp-served@theseus`.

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

ty and TypeScript 7 take tens to hundreds of MB.

**8G does not hold rust-analyzer in every use.** Past its `MemoryMax=` the whole service is ended and started again, and
Theseus connects again at the next call; so with warming off it works, and now and then starts over. **With warming on, 8G
ends it before it is ready, every time.** The example is for a machine of 24 GB that also compiles. With more memory:
`MemoryMax=12G` (`systemctl --user edit theseus-lsp@rust-theseus`) held every use measured with warming off, and warming
on (`cachePriming.enable = true`) wants 16G. A first question can pass Theseus's 30 seconds on a server that was not warmed: it is answered when asked
again.

## Stop, change, remove

- A change of the config file: `systemctl --user restart theseus-lsp@<name>`.
- Stop for good: `systemctl --user disable --now theseus-lsp@<name>`, and remove its entry from Theseus's config.
