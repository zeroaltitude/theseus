# The light mask: a shell child does not see Theseus's own state (2026-12-05)

On 2026-12-05 the owner amended build 230: "removals of any pattern matching for commands to see security". The gate
stopped reading command lines that day (the program floor, the shell reader, issue 72's lookup exemption, the argv
prefix lists, the sealed sets' scan of a call's text). What keeps a command from Theseus's own state since is not a
reading of what it says but what its process can see: every shell child at L0, a `proc.run` job's command and a
terminal's program, is born under the light mask. The owner approved the design at 09:53 the same morning ("I like the
implementation you suggest -- we do have to have a way to sudo, but we should bring that back independently of shell
commands"); sudo is its own tool (`proc.sudo`), outside the mask.

## What it hides

`Sandbox::mask` (`crates/theseus-core/src/sandbox.rs`) names, and `theseus_kernel::mask` covers, in the child's view:

- **the floor**: every path `toolrun/guarded.rs` puts there (every store a daemon can serve and the spool and the
  index beside each, the config change directory, the bindings file, the owner's instruction file, the crash files,
  the key file of Theseus's own MCP server, the 1Password CLI's credentials, the token file the daemon was given, the
  config file and its copy, the sealed holdout sets, the owner's second proof) and the prompt files the book names
  (`toolrun/prompt_floor.rs`, through `Sandbox::hide`);
- **the copies kept beside a floor path** that are there when the child starts (`toolrun::copies_beside`, read again
  at every spawn): an entry of the same directory named as a floor path with a `.` and more after it (a
  `bindings.toml.bak-<when>`, a settings file's `theseus.toml.bak-<ms>`), or a store's cold copy
  (`store-cold-<when>-format<n>`). The gate holds a typed path in one by its name (`toolrun::in_a_copy`);
- **the 1Password CLI's daemon socket** (`sandbox::vault_daemon_socket`, `$XDG_RUNTIME_DIR/op-daemon.sock`), beside
  its credentials in `~/.config/op`. It is the mask's alone: no file tool is given a socket;
- **the daemon's socket** (`Sandbox::hide`, from `theseusd`'s start): a shell child cannot reach the daemon through
  its socket, so the CLI inside a job finds no daemon there (`toolrun/own_command.rs` still answers a `theseus <look>`
  line with its look tool before anything runs). The daemon's loopback web port is network, which the mask leaves as
  at L0: see "What it does not do";
- **the owner's terminal multiplexers' control sockets** (`sandbox::multiplexers`): Rex's runtime directory
  (`$XDG_RUNTIME_DIR/rex`), herdr's (`$XDG_CONFIG_HOME/herdr`, holding `herdr.sock`) and a socket
  `HERDR_SOCKET_PATH` names, each covered whole, so that a server started after the job is still out of its reach; a
  tmux socket `$TMUX` names, and screen's directory (`/run/screen`). A multiplexer's socket can type into the owner's
  own panes;
- **every other door to something outside the mask that would run a program or read a file for the child**
  (`sandbox::doors`; Tabitha's ruling of 14:40 on review r1's B2: a class, not one socket): Docker's socket (the owner
  is in the docker group, so it is root's power), WSL's interop sockets (`/run/WSL`: a Windows program starts outside
  the namespace and sees the whole tree through `\\wsl.localhost`), an X server's sockets (`/tmp/.X11-unix` and
  WSLg's: a client can type into another's window), the installer's (`/run/subiquity`), and in the temporary
  directory the owner's ssh agents (`ssh-*`), a Codex daemon's (`codex-daemon-<uid>`) and an OpenClaw browser's
  (`oc-br-*`) directories, and the agent `SSH_AUTH_SOCK` names;
- **other agents' credentials and control files** (`sandbox::agent_credentials`; Tabitha's ruling of 16:45, the same
  class carried to files): with one, a command could have something outside the mask act for it over a port, which
  no cover reaches (OpenClaw's gateway runs commands for whoever holds the token in its config), or act as another
  agent. Covered: OpenClaw's homes, `~/.openclaw` and every `~/.openclaw-*` (each agent's state and workspace, the
  gateway's config and tokens, a vault service token file), with `~/.config/openclaw` and `~/.cache/openclaw`; Claude
  Code's credentials (`~/.claude/.credentials.json`) and its daemon's control key and dispatch directory
  (`~/.claude/daemon`); Codex's credentials (`~/.codex/auth.json`) and its app server's control and daemon
  directories. Their settings, transcripts and caches are not covered;
- **the runtime directory and tmux's, made the child's own** (`sandbox::private_dirs`, `MaskSpec::private`):
  `$XDG_RUNTIME_DIR` holds the user manager's socket and the session bus (`systemd-run --user` would start a service
  outside the mask), gpg-agent's, the keyring's, Claude Code's and 1Password's sockets and whatever else the owner's
  services keep; `/tmp/tmux-<uid>` holds his tmux servers'. Each is covered by an empty, writable tmpfs of the child's
  own: nothing of the owner's is in it, and a job may still keep a lock there or start a server of its own. Where
  `$XDG_RUNTIME_DIR` names another directory, `/run/user/<uid>` is made the child's own too (issue 79): gpg finds its
  agent there whatever the variable says.

## The signing door (issue 79, 2026-12-06)

The owner's ruling of 10:39 (option 1): a masked command may sign, through a door the daemon filters, and can never
read the passphrase back or change the agent. With `[signing] key` set, the daemon serves a socket at
`<state>/signing/door.sock`, in a directory every mask hides, and the mask shows it to the child where its gpg looks for
the agent, inside the private runtime directory (`MaskSpec::doors`): the child takes the socket by an `O_PATH`
descriptor right after its namespaces are made, before any cover can hide where it is, and binds it once the private
directories are made, the directories between made its own (0700), the bind read-only where the filesystem allows it.
It binds only the daemon's socket itself: the path opened without following a link in its last part, and the file of
the device and inode the daemon recorded when it bound it (`MaskDoor::dev`, `ino`), so a socket swapped in at the path
shows the child nothing. A door that cannot be made is passed over, and the child starts without it.

The door (`theseus_core::signing`) judges each line the job's gpg sends on its own, against an allow list read off
the agent's own log for gpg 2.2 and 2.4: `RESET`, `NOP`, `BYE`, `GETINFO version`, `HAVEKEY` and `KEYINFO` for the
key's own parts (`HAVEKEY --list` answered at the door with them alone), `SIGKEY` for a part that may sign,
`SETKEYDESC`, `SETHASH` and `PKSIGN`. Every `OPTION` is answered at the door, which sets `pinentry-mode=error` on the
agent itself, so no pinentry ever asks the owner for a job and the loopback mode, which would ask the job, is never on;
an inquiry from the agent is cancelled at the door, never relayed. Everything else is refused ("Forbidden") and never
reaches the agent: reading a passphrase back, presetting or clearing one, exporting, importing or reading a key,
decrypting, a smartcard's requests, the agent's value store, reloading or killing it. Each line that passes is made
again from what was read. With `[signing] passphrase` set too, the daemon presets the passphrase into gpg-agent itself
(the request `gpg-preset-passphrase` sends, on its own connection), once it serves and whenever a signature finds the
key locked. Rows: `signing.ready`, `signing.preset`, `signing.signed` (no hash, no signature) and `signing.refused` (the
request's word alone). With `[signing]` set, the mask also hides, from the daemon's first job on (before the door's
setup has run: review r1's B1), the door's own directory (made when the runtime is built) and, in the GnuPG home each
child's own environment names (`Sandbox::mask_for`: its login shell's or its call's `GNUPGHOME`, else `~/.gnupg`; review
r2's B1), the agent's key files (`private-keys-v1.d`: the agent does every secret-key operation, so a job's gpg never
needs them) and the sockets the agent keeps there, or the whole home where gpg keeps the agent's sockets in it for want of
a usable `/run/user/<uid>` (review r2's B2: a socket made after a child started would be outside a cover of its name;
a job's gpg is then of no use there, and there is no door). Where the agent's socket is not inside a directory a job gets
of its own, there is no door and the daemon presets nothing; nor does it preset while a job a restart left running still
runs with the view the build that started it gave it: it never unlocks an agent a job could reach (reviews r1 and r2,
B2 and B1). What the mask cannot do is change the view of a job that is already running: a job started before an install
keeps the view its own build gave it until it ends.

A cover holds only for a path there when a child starts (review r3's B2): a directory made later shows in the child.
So the daemon makes what it covers of a GnuPG home that is a directory and not there yet, this user's alone (0700, as
gpg makes them), before it starts a job: the home and its key files' directory (`private-keys-v1.d`, there before the
key's first import), or the whole home where it is covered whole; where the key files' directory is a link to a
directory not there yet, that directory is made, so the cover the kernel reads through the link holds it (review r4's
B1). It does so at its start for the job environment's home, and for each child's own home as its mask is made
(`signing::settle_dir`, `settled_covers`, `Sandbox::mask_for`); nothing is made inside what the mask already covers,
and where a directory cannot be made the one above it is covered. The agent's sockets are asked for, not assumed
(review r3's B3): every `*-socket` entry `gpgconf --list-dirs` lists (the agent's four and dirmngr's), every
`*-socket` option of the home's `gpg-agent.conf` (an `extra-socket` or `browser-socket` there is in no gpgconf
listing, nor in gpg 2.2's `GETINFO`), and what the running agent's own command line names (`--extra-socket`,
`--browser-socket`, its `--options` file: its pid from `GETINFO pid`, then `/proc/<pid>/cmdline`, which its user may
read; its `/proc/<pid>/fd` it may not, review r4's B4), at the daemon's start when an agent already runs and at the
setup. A socket inside a directory a job gets of its own needs no cover; one in the GnuPG home has the whole home
covered; any other has the directory it is in covered, made 0700 first when it is not there, never the socket's own
name, since such a cover holds only while that socket is there and an agent that makes it again unlinks the covered
one (review r4's B2). Each is judged by where its directory leads, links and `..` read through, not by how it is
spelled (review r4's B3). A directory jobs need that holds such a socket is covered all the same: the agent's sockets
belong in the runtime directory or the GnuPG home. Where the running agent's command line cannot be read, what is
known is covered and there is no door.

**Installing the first build with the door (#232, review r3's B1).** A job started under #231 and still running at the
restart keeps #231's view, which covers nothing of the GnuPG home: it can read the encrypted key files, and no mask can
change a running process's view. The daemon holds its preset while such a job runs, but that does not hide the files.
So the #232 restart is done with no Theseus job running (the operator checks, or lets them end first); every job after
it gets the covers.

What a job can still do: have that key, and no other, sign anything while it is unlocked.

Not `[sandbox]`'s `CREDENTIALS` (`~/.aws`, cargo's): L0 keeps the operator's own credentials, as it always has. A
path that does not exist when the child starts is not covered (a bind needs a target); one that is there is covered
wherever the child could see it (`Mounts::exposures`, read off `/proc/self/mountinfo`; each such place this process
can reach is covered whatever it shows now, since a filesystem mounted over the path a part came from changes what
that path shows, not what the part's bind elsewhere shows, review r2's B3):
through every other mount of its filesystem that shows it or a place above it (WSL mounts its root filesystem a second
time at `/mnt/wslg/distro`, which shows `~/.theseus` again, and the runtime directory again under `/mnt/wslg/run`),
through a mount elsewhere whose root is a part of it (a bind of a directory or a file inside it, review r1's B3), and
the same for every filesystem mounted below it.

## How

In the child, between its clone (`theseus_kernel::spawn`, a wrapper's L0 command) or its fork (a terminal's program,
`term/pty.rs`; a test's in-process wrapper) and its exec, on memory made before (`Mask::new`), raw system calls only:

1. `unshare(CLONE_NEWUSER | CLONE_NEWNS)`; `setgroups` denied; the uid and the gid each mapped to themselves; `/`
   made recursively private, so no mount of the host reaches the child after it starts and none of its leaves it.
2. A small tmpfs on the first directory to hide; an empty file made in it and bound read-only over each file to hide
   (a socket is a file here), then unlinked; that tmpfs made read-only, the first directory's cover. A fresh read-only
   tmpfs over each other directory. Every cover is `nosuid,nodev,noexec`. Then a fresh writable tmpfs
   (`nosuid,nodev`, 64 MB) over each private directory.
3. `PR_SET_NO_NEW_PRIVS`, then the working directory taken again (a directory the mask hides is its cover there),
   then the exec, which drops every capability the user namespace gave: the uid is not 0 in it.

The wrapper that does this runs outside every mask and sandbox, so it never starts with a variable that steers the
dynamic loader (`LD_AUDIT`, `LD_PRELOAD` and every other `LD_*`, `GLIBC_TUNABLES`, `GCONV_PATH`): `job::loader_var`,
left out of its environment by `spawn_detached`, and refused in a tool call's `env` (`toolrun::forbidden_env`), since
what such a variable loads would run in the wrapper before any mask is made (review r1's B1).

So a hidden file reads empty and takes no write (`EROFS`), a hidden directory lists nothing, a hidden socket is no
socket. The child cannot unmount a cover (no capability); a user namespace it makes of its own gets the covers locked
(`MNT_LOCKED`), so neither `umount` nor a non-recursive bind of a parent shows what is under one; `/proc/<pid>/root`
of a process outside is refused (another user namespace's, `cap_ptrace_access_check`); no setuid program and no file
capability raises it. A mask that cannot be made is a command that does not start, with the step that failed
(`spawn::child_error`); a daemon that runs as root gets none, since root keeps every capability over a namespace of
its own (`mask::ROOT_REFUSED`).

## What is as at L0

The network, writes outside the covers, `/proc` and the process list (`pgrep -x theseusd` finds the daemon; a process
of another user shows as uid 65534 in the child's view), the operator's uid and gid and the job's environment.
`git`, `cargo`, `node`, `gh` and `journalctl --user` work. A completion's `detail.mask.covered` counts what the child
was masked from.

What the doors' covers stop inside a masked child, by design: `systemctl --user` and `systemd-run --user` (no user
manager: `look.theseus` tells the daemon's unit's state), `docker`, a Windows program (`cmd.exe`, any `*.exe`), the
owner's gpg-agent (`git commit -S` signs only through the signing door, when `[signing]` names a key) and ssh agents
(a key with a passphrase), an X11 window, the keyring's Secret
Service, the owner's tmux and screen servers (a job's own tmux works, in its own directory), and the `openclaw`,
`claude` and `codex` programs as the owner (their credentials are covered), or anything kept under `~/.openclaw`.

## What it does not do

- **Signals**: the child is the operator's uid, so it can still signal the daemon. Landlock's signal scope could close
  that (ABI 7 here); the owner has not asked for it.
- **setuid programs**: `sudo`, `su`, and a snap's `snap-confine` do not run as their owner inside the user namespace
  (root is not mapped, and `no_new_privs` is set). Root work goes through `proc.sudo`, whose job is outside the mask.
- **What is not on the floor**: the mask hides exactly what the floor and `hide` name. Anything else in the state
  directory is as readable to a command as it is to a file tool.
- **Later paths**: a floored path created after the child started is not covered in it (the herdr and Rex directories
  are covered whole for that reason).
- **The loopback ports**: the cockpit's WebSocket (`[web]`) and, when it is on, Theseus's own MCP server listen on
  loopback, and the network is as at L0, so a shell child can reach them as any local process of the owner's can. An
  answer to a card from a job's process is refused there as it was on the socket: `peer.rs` traces the loopback
  client to its process and up its parents to a job's wrapper (theseus-6qy), which still works under the mask, since
  the daemon is in the user namespace that owns the child's. The MCP server asks for its key, which is masked. Any
  other service of the owner's on a loopback port is reachable the same way, with whatever key it asks for (an agent
  gateway that runs commands for a token it keeps in a file the child can read is such a door): only a network
  namespace closes those, and the owner keeps the network as at L0.
- **Abstract sockets**: an abstract unix socket is the network namespace's, not a path, so no cover reaches it. None
  is bound on the owner's host (checked 2026-12-05); an X server or a bus that listens on one is reachable.
- **A second name**: a cover is over a path, not an inode, so a hard link to a hidden file or socket made elsewhere,
  outside the mask, is not covered (the theseusd `job_approval` tests make one on purpose).
- **Writes that something outside acts on later**: writes outside the covers are as at L0, so a command can still
  change what the owner's shell, his user manager or another agent runs later (a shell's rc file, a user unit and
  its `wants` link, an agent's hooks or settings, a repository's git hooks). That is persistence, which lane B's
  `persistence` label tells the owner about; the mask does not stop it.
- **Other secrets of the home**: the operator's own credentials stay readable at L0, as they always were (`~/.aws`,
  cargo's, `gh`'s); so does any key file of his that is not an agent's credential or control file named above.

## Cost

Measured on this host (WSL2, kernel 6.18): see the lane's report, `~/reports/theseus-no-command-floor/report.md`
("The mask's measurements"), and the ignored test `mask::tests::the_mask_costs_a_spawn_this_much`.

## Tests

`theseus-kernel`'s `mask/tests.rs` (real children, as a wrapper starts them: reads, listings, writes, a socket, the
covers against `umount`, a nested namespace and `/proc/<pid>/root`, ordinary commands and the network, WSL's second
mount, the mount table's exposures, a private directory, and a part of a hidden directory bound elsewhere, made in a
namespace of the test's own); `theseus-core`'s `tests_mask.rs` (a real `proc.run` naming the floor and the sealed
sets), `term/tests_mask.rs` (a terminal's typed commands, and a terminal opened inside a hidden directory),
`sandbox/doors.rs` and `sandbox`'s list test; `theseusd`'s `job_wrapper` (no loader variable reaches the real
wrapper: an `LD_DEBUG` trace and an `LD_AUDIT` canary) and `job_approval` (the daemon's own socket, from a real job).
