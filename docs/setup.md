# Setting it up

**Theseus needs two keys: one for Claude and one for Jev.** With those it runs and works in full, in your terminal and on its own web
page. Everything else is an addition. Each has one way in: the same command, its key in the same place, a word in the same line of
`theseus health`. One that is not there is never a fault; Theseus does without it and does not bring it up.

Theseus runs on Linux only, by design. An agent of yours can do this for you: say "Set up Theseus on this machine for me",
with this repository's address, and it follows [agent-setup.md](agent-setup.md). Yourself, it is a few commands, from a
checkout of this repository:

```
scripts/setup.sh --plan        # what this machine has and lacks, and what it would do; changes nothing
scripts/setup.sh --apply ID    # do that plan, in the background: Rust and Node for you alone, the build, the programs in ~/.local/bin
scripts/setup.sh --wait        # wait for its end, and hear how it ended
~/.local/bin/theseus init      # asks for two things only you can get, tries each, offers the rest, and starts it
```

`--plan` says each step as `done`, `to do` or `yours`. What is yours comes with its command: at most one line with sudo,
for a compiler, cmake and curl, where they are missing. `--apply` takes the ID the plan ended with, asks nothing, and does what was
shown. When something has changed since, it does nothing and says so. The build takes 20 to 30 minutes, longer on fewer than eight cores, and is silent for much of it.

`--apply` works apart from your terminal, which you can close (on WSL leave one window open: Windows stops the machine with the last
one). Its log is `~/.cache/theseus/setup/log`, with a line a minute, and
`--wait` ends with the status the work ended with. While one works, `--plan` says so and a second `--apply` is refused.

Run it again whenever you like: a step whose work is done says so and changes nothing, so after a `git pull` the same three
lines build what changed, install it, and restart the service.

## What you need

Two things only you can get. Each is made on its maker's own page. The build takes long enough to get
them meanwhile:

<!-- the needs of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Claude** | the model that thinks and answers | <https://platform.claude.com/keys/api-keys>: make an account, buy credit under Billing, then press Create key | A card and prepaid credit. Roughly $2 to $60 a month for 40 messages a day, by the models it uses, and more when it works with tools |
| **Jev** | the judge that picks a model for each message and checks whether an action can be undone, from TypeSafe | <https://console.typesafe.ai/keys>: sign in, add credit under Settings, Billing, then make a key | A card and prepaid credit; there is no free amount. Less than $1 a month for 300 judgments a day |
<!-- its end -->

### Worth adding

`theseus init` offers these in one list after that, and one Enter goes on without them. They can be had any time by the same command.

<!-- the additions of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Web search** | so that it can look things up, with Brave | <https://api-dashboard.search.brave.com/app/keys>: make an account, take the Search plan, then press Add API Key | A card. The first 1,000 searches each month are free, the next 1,000 cost $5 |
| **Discord** | where you talk to it from anywhere, and where it tells you what it did | <https://discord.com/developers/applications?new_application=true>: give your bot a name and press Create; on its Bot page turn on Message Content Intent and save, then press Reset Token and copy the token | A Discord account. No payment is asked for |
<!-- its end -->

And a machine:

- **Linux with systemd**, and your user manager running (`systemctl --user` answers). On WSL2, `/etc/wsl.conf` needs
  `systemd=true` under `[boot]`; [user-service.md](user-service.md#wsl) has the WSL notes.
- **cgroup v2**, the unified hierarchy: every current distribution's default.
- **20 GB of disk and 8 GB of memory** (swap counts), for the build.
- **A C and C++ compiler, make and cmake**, and curl to get the next two with, from your system's packages. The plan has the line that gets them.
- **Rust and Node.js** (22 or later, with npm, for the web page). `--apply` gets the ones this repository pins if they are
  missing, from rust-lang.org and nodejs.org, each checked against its published sum, into your home folder.
- **550 MB from huggingface.co**, once: [memory's model](#memorys-model), which `--apply` gets too.
- **A place for the keys**: files only you can read, which `theseus init` makes, or environment variables, or 1Password
  ([below](#keys-in-1password)).

The rest can wait, or be left out: language servers, AWS, GitHub, Google, voice, other model providers, 1Password.
A copy that outlives the machine needs an AWS account: [back-up-and-restore.md](back-up-and-restore.md).

## The settings: `theseus init`

`theseus init` (issues 121 and 177; it runs `theseusd init`) takes you through the two, offers web search and Discord, asks whether a task may
start by itself and what this server is called among others (you need that only to pair it with another one), and then starts Theseus as your
service, on a yes.

1. **Each key** is pasted with nothing shown and tried at once: one short answer from Claude, one question to
   Jev, one search where you add that, all together about a cent. A key that is refused is asked for again, and a word says why. One that works goes into
   `~/.theseus/secrets/`, mode 600, and the settings name that file. Instead of a key you can give a reference: `env:NAME`,
   `file:PATH` or an `op://` one. When a maker can't be reached just then, the key is kept, that is said, and you go on.
2. **What is worth adding** comes after that: web search and Discord, in one list. Enter goes on without either; `discord` adds that one alone. For Discord the bot connects and the terminal shows a one-time code. Send the bot that code in a direct
   message from your own account (invite it to a server of yours first if you share none; the terminal gives the link). Only
   whoever sends that code is bound as the owner; five wrong codes end the pairing.
3. **You can leave it** at any question: Enter goes on to the next, and what you gave is in the settings already
   (`~/.theseus/theseus.toml`, never with a key in it; `~/.theseus/bindings.toml` says who you are on Discord). The same
   command goes on from there. It is done when both keys are there, and starts nothing before.
4. **Tasks**: when you give Theseus a task, it asks before it starts, each time, unless you say here that it may start by
   itself. The setting is `[tasks] start`, `"ask"` or `"auto"`, and you can change it later by asking Theseus to.
5. **The rest**: the service and language servers ([lsp-service.md](lsp-service.md)) are offered in a sentence each. The last
   can wait.

`theseus init --keys` is only your own part of it, 1 to 4. An agent that sets Theseus up asks you to run that, and does the
rest with `theseus init --plan` and `--apply ID`. Run it again to change a key: it changes what you answer, and nothing else
of the settings, and keeps the file as it was as `<file>.bak-<time>`. A Theseus that runs takes the change up when it starts
again: `systemctl --user restart theseusd`.

`--yes` asks nothing (every answer from `--model-key`, `--search-key`, `--jev-key`, `--token` and `--name`), and `--dir` writes
somewhere else (the config then names its own state directory, and the daemon is started with `--config`).

### When one is missing, or stops working

**A Theseus whose settings lack one of the two answers nothing** but which one it is and the command that mends it: `theseus
init --keys`. It says so in `theseus health`, in its log and wherever you write to it; `theseusd check` fails with the same
words. (Settings without any line for Claude's key do not load at all; the same command mends them.) It reads that off the settings
alone. A key that its maker refuses, a vault or a file that can't be read, and a maker
who is down for a day are something else: Theseus starts and works on without that part, says so, and has it back when it
is back.

### Without web search, without Discord

Nothing is said of either in the settings, or it is turned off there: it is all the same. `theseus health` has one line for it, `not set
up: Web search, Discord`. To add one, run `theseus init`. To take one away, take its key out of the settings or ask Theseus to; that is
a change like any other. Theseus takes it up when it starts again.

- **Without web search** Theseus has no tool for it and is not told of one. It still reads an address you give it.
- **Without Discord** you talk to it in the terminal (`theseus ask`, `theseus tui`) and on its web page. Whoever runs it is its owner; no
  name has to be set. What it asks you is asked there, and answered there. What it would write to your direct messages is in a
  conversation called **Notices**, which both show: reminders, the morning note and the digest, money lines, what a routine reports.
  Where a message on Discord has a button, the notice names the command. Nothing reaches your phone.
- **Discord taken away** from a Theseus that had it: what was still to be sent there is told in Notices.

The pairing's link asks for what a DM and channels need. The invite link Theseus prints later in health (a bound guild
the bot is not in, task channels it may not make) asks for Manage Events and Create Events too while
`[discord.calendar]` is on, which the guild calendar needs to write its events; when Discord refuses the calendar
(403), health's line gives that guild's grant link, the guild preselected (issue 141).

## Memory's model

Memory finds things by their words and by their meaning. The second takes a model, `nomic-embed-text-v1.5`, that runs on your
machine: 550 MB, two files. The `memory` step of `scripts/setup.sh --plan` gets them into `~/.cache/theseus/models`
(`[index] weights_dir`), each checked against the sum in `crates/theseus-index/src/embedder.rs`. While they are not there memory
goes by words alone, `theseus health` says so, and nothing else is missing. Theseus finds them by itself once they are.

There is no such step where the settings can't be read by the script (a note in 1Password) or name the folder with a variable, and
a run without a plan leaves it out. By hand: `tokenizer.json` and then `model.safetensors`, from the page of
`nomic-ai/nomic-embed-text-v1.5` on huggingface.co, at the `revision` that file names, into `nomic-embed-text-v1.5/` in the folder
that health names.

## Keys in 1Password

Every key can stay in a vault: the settings then name each as `op://<vault>/<item>/<field>`, and the daemon reads them at its
start with a service account's token. You need the `op` command, and that token in a file only you can read (mode 0600);
[user-service.md](user-service.md#a-token-file) shows three ways to make the file without the token ever showing on a
command line. Name the file, and `scripts/setup.sh` does the whole of it, settings and service included:

```
scripts/setup.sh --dry-run --op-token-file ~/.config/theseus/op-token    # what it would do; changes nothing
scripts/setup.sh --op-token-file ~/.config/theseus/op-token              # do it
```

On a new machine that run writes `/etc/theseus/theseus.toml` and stops at step 5 below: its `[secrets]` are placeholders. Put
your own vault's reference in place of each one. Theseus needs `anthropic_api_key` and `jev_api_key`; of a service you don't use take out the line, and with a model provider's its table under `[providers]` and
the `[profiles]` that name it. Then run the same command again: it names one more command, which tries them and introduces you to
your bot, and after that it goes to its end. It checks the config, installs and
starts the service, and shows its health. The directory `/etc/theseus` takes sudo once, and is made yours.

## What `scripts/setup.sh` does

Without a token file, without `--config`, and with no settings on the machine yet, it ends after step 3, and `theseus init`
does the rest. Where there are settings, it goes to the end. It goes on with what an installed service names: its config, its
state directory, its socket and its token file. Two services it leaves as they are, and says so: one whose program is in a folder
only an administrator can write ([below](#a-root-owned-install)), and one whose config is a note in 1Password; that one starts
again when its programs changed.

Each step prints one line per thing it checks or does, and the commands it runs with a leading `+`.

1. **Preflight**, read-only: Linux and not root; your systemd user manager, and whether linger is on; cgroup v2;
   a compiler and cmake; the pinned toolchain; node and npm; `op`, when the config names `op://` references; and the token file, by
   `stat` alone (a regular file, yours, mode 0600 or stricter, not empty). A `FAIL` stops the run before anything
   changes, and says how to fix it.
2. **Build**: `scripts/build.sh --profile release`, the install profile: the cockpit (the web page the daemon embeds), then the
   host's glibc build of the six shipped binaries (`theseusd`, `theseus`, `theseus-tui`, `theseus-sim`, `theseus-index`,
   `theseus-lspd`; `theseus-sim` is built for the benches and the size check, and stays in `target/`). A build of this very
   checkout that is there already is not made again.
3. **Install**: each of the other binaries into `~/.local/bin` (`--prefix`), by a copy to a temporary name and a rename over the
   old one, so a running daemon keeps its image until it restarts. A binary that matches the build is left alone.
   In a git checkout it also installs the main-tree guard (`scripts/main-tree-guard.sh`), a hook that keeps the main
   working tree on `main`; a `post-checkout` hook already there that it did not write is left alone, and said.
4. **Config**: when `/etc/theseus/theseus.toml` (`--config`) does not exist and there is no `~/.theseus/theseus.toml`, the script writes it from the
   template: `theseusd example-config --for-this-host` (the template, with the sandbox as the default only where its own test runs a job on this machine, and the reason in the header where it does not), cut by `theseusd config --sparse` to what differs from the defaults, with
   `[tools] projects_dir` set to `~/projects` and a header that says where it came from. Every `[secrets]` entry is
   an `op://<vault>/<item>/<field>` placeholder for you to fill in, and the script asserts that before it writes:
   no secret value, and no run of characters that could be a token, is ever written. When `/etc/theseus` is
   missing, it is made once with `sudo install -d -o <you> -g <your group> -m 0750 /etc/theseus`, and the file is
   yours, mode 0640. sudo asks for your password itself; the script never sees or keeps it. **An existing config
   is never overwritten**: the script says which keys differ from the template (only yours, only the template's,
   or another value), and never a value.
   The config is compared with this host's template, so one written before the sandbox default was chosen by the
   host lists `[sandbox] default` as a difference where the sandbox runs; nothing is written.
5. **Check**: `theseusd check` with the installed binary, which resolves every secret and exits. Where a key is
   the service's own variable (`env:NAME`) and this shell has it not, only the service can say, so this step is left out and
   step 7 shows what it could read. While a
   `[secrets]` entry is still a placeholder, or the config names `op://` references and no token file is named,
   the run stops here (exit status 3) and says what to do.
6. **Service**: `scripts/user-service.sh install --yes`, which writes the user unit, turns on linger, and starts
   it ([user-service.md](user-service.md) has every step), then the unit's own checks: no stop hook,
   `KillMode=process`. When the unit already matches the plan and its daemon answers, there is nothing to
   do; when a binary changed under it, a restart runs the new one.
7. **Health**: `theseus health` on the daemon's socket, once its secrets have resolved. Its first line names which
   killer features are on: memory, Jev, outbound substitution of the vault's values, and the budgets.

## Where the config lives

`theseusd` finds its config in this order (theseus-5aqz):

1. `--config <file or op:// reference>`;
2. `THESEUS_CONFIG`;
3. `~/.theseus/theseus.toml`, if it exists;
4. `/etc/theseus/theseus.toml`, if it exists.

`theseusd config` prints the source on its first line, and how the lookup found it; `theseusd check` names it on
its `ok:` line; and `theseus health` says `config: file <path>`. The unit names the file outright (`--config` in its
`ExecStart`), so a file that appears later in another place changes nothing for the service.

The file holds only what differs from the defaults: `theseusd example-config` documents every key, and `theseusd
config --sparse` cuts a config to what differs. To change it: edit it, run `theseusd check`, then
`scripts/user-service.sh restart`, because the daemon reads a config file only when it starts. Install a build that
knows a new table before you add the table: the loader refuses a key it does not know.

## Options

| Option | What it does |
|---|---|
| `--plan`, `--plan --json` | Prints the plan, for a person or for a program, and changes nothing. |
| `--apply ID` | Does the plan of that ID in the background, and asks nothing. Another plan by now, or something of yours that comes first: nothing is done. |
| `--wait` | Waits for the end of what `--apply` began, says how it ended, and ends with its exit status. Off a terminal it comes back after nine minutes. Also beside `--apply ID`. |
| `--dry-run` | Prints every step and every command that would change something, and runs none of them. The preflight's reads run; nothing else does. |
| `--op-token-file FILE` | The service account's token file (default `$THESEUS_OP_TOKEN_FILE`). The check resolves the config's references with it, and the unit names it. |
| `--prefix DIR` | Where the binaries go (default `~/.local/bin`). |
| `--config PATH` | The config file (default: the installed service's, else `/etc/theseus/theseus.toml`, else `~/.theseus/theseus.toml`). |
| `--unit NAME` | The user unit (default `theseusd`). Another name is a second daemon beside yours, and needs the next two. |
| `--state-dir DIR`, `--socket PATH` | The daemon's state dir and socket, written into its unit. |
| `--no-build` | Installs what the target dir's `release` build holds, without building. |

Exit status: 0 done, or nothing to do; 1 a step failed; 2 a usage error, or a plan that is another one by now, or a setup under way;
3 stopped for you to act, as its last lines say; 4 `--wait` came back before the end. `--apply` alone ends with 0 once the work
has begun.

## A second daemon beside yours

To try a build, or to prove the script itself, without touching your own daemon, give a scratch run its own of
everything, and say that it is one: `theseusd --scratch`, or `THESEUS_SCRATCH=true`, works with the keys it has, where any other
Theseus needs its two. It stays off Discord. `theseus health` says so on its first line.

```
D=/tmp/theseus-scratch
THESEUS_SCRATCH=true scripts/setup.sh --prefix $D/bin --config $D/etc/theseus.toml --unit theseus-scratch \
  --state-dir $D/state --socket $D/sock --op-token-file ~/.config/theseus/op-token
```

Its config must keep off your daemon's places: `[discord] enabled = false` (one bot answers in one place), and
`[web] enabled = false` or a `[web] port` of its own (yours is 7433). Take it away with `scripts/user-service.sh
--unit theseus-scratch uninstall`, then delete the directory.

## A root-owned install

Some machines keep the service's program where only an administrator can write: the unit's `ExecStart` names
`/usr/local/lib/theseus/<commit>/theseusd` (a directory for each build), or the one `/usr/local/lib/theseus/theseusd`
that `theseusd install --separate` makes. Theseus can install there what it landed on `main`, once the administrator has set up a
helper ([root-install.md](root-install.md)) and `[landing] install` is true. It works for the first layout alone, a directory for each
build. Everywhere else Theseus installs nothing: a change lands on `main`, you are told once that it is not live and why, and you
install it by hand.

The step by hand, for a build made with `scripts/build.sh --profile release` from a clean `main`:

```bash
# a service whose program sits in a directory named for a commit
sudo install -d -m 0755 /usr/local/lib/theseus/<commit8>
sudo install -m 0755 <build>/release/{theseusd,theseus,theseus-tui,theseus-index} /usr/local/lib/theseus/<commit8>/
PATH=/usr/local/lib/theseus/<commit8>:$PATH scripts/user-service.sh install --yes   # points the unit at it
scripts/user-service.sh restart
```

For a service that runs one fixed directory, the step is the second command with that directory, then the last one.

**The commands in your terminal** (`theseus`, `theseusd`, `theseus-tui`, `theseus-index`) are most easily links in
`~/.local/bin` to the build the service runs. When Theseus installs a build itself, it points such links at it once the build
has come up healthy, and back when it did not. It touches links into `/usr/local/lib/theseus/<commit>/` and nothing else: a file
of yours, or a link that leads elsewhere, stays, and the note about the install names it. After an install by hand the links are
yours to move: `theseus health` ends with a `command:` line while the command and the service are not of one build, with the
command that mends it.

## By hand

The same steps, one at a time:

```bash
(cd cockpit && npm ci && npm run build)          # the cockpit first: it is embedded in theseusd
scripts/build.sh --profile release
for b in theseusd theseus theseus-tui theseus-index theseus-lspd; do
  cp target/release/$b ~/.local/bin/.$b.new && mv -f ~/.local/bin/.$b.new ~/.local/bin/$b
done
sudo install -d -o "$(id -un)" -g "$(id -gn)" -m 0750 /etc/theseus
theseusd example-config > /tmp/template.toml
theseusd --config /tmp/template.toml config --sparse > /etc/theseus/theseus.toml && chmod 640 /etc/theseus/theseus.toml
#   then edit it: put your vault's op:// references in [secrets], and your projects directory in [tools].
theseusd --op-token-file ~/.config/theseus/op-token check
scripts/user-service.sh --op-token-file ~/.config/theseus/op-token install
theseus health
```
