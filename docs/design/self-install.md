# Theseus installs what its own loop joined (issue 22, last line)

On a machine whose service runs programs from a directory only the administrator can write
(`/usr/local/lib/theseus/<commit8>/`), the self-improvement loop can join a change to main and cannot make it the
build that runs (issue 20 makes the loop say so). The owner, 2026-11-16: it should
be able to. This note says first what that directory protects today, because that is what is being traded, then the
helper that does the one thing, the administrator's one-time step, and the daemon's side.

## What the root-owned directory protects today, and what it does not

The service is a **user** unit. `theseusd install --user` writes it to `~/.config/systemd/user/theseusd.service`
(`crates/theseusd/src/install/modes.rs`, `user_unit_path`), owned by the operator, and `ExecStart` names the daemon's
program by absolute path. Nothing makes that file, or the user manager that reads it, the administrator's:

- the floor (`crates/theseus-core/src/toolrun/guarded.rs`) names the config, the store, the token and the sealed sets,
  and does not name the unit or `~/.config/systemd`;
- an L0 job runs as the operator (AGENTS.md, "The security posture": "an L0 job can strip its environment, or talk
  to the socket itself"), and so can any other program the operator runs;
- `systemctl --user daemon-reload` and `restart` ask for no password, and a drop-in
  (`~/.config/systemd/user/theseusd.service.d/*.conf`, which `docs/user-service.md` says is never touched) overrides
  the unit's `ExecStart`.

So a program running as the owner can already make the next start of the daemon run **any program of its choice**:
write its own build anywhere it can write, point the unit (or a drop-in) at it, restart. It did not need the
administrator, and it still does not.

What the root-owned directory therefore stops, exactly:

- **In-place replacement** of the program the unit names, and of the three programs beside it (`theseus`,
  `theseus-tui`, and `theseus-index`, the index tender the daemon starts from its own directory). A program running
  as the owner cannot overwrite `/usr/local/lib/theseus/<commit8>/theseusd`; to change what that path holds it needs
  the administrator's password.
- **A silent swap.** Changing the running build that way is a change of the unit, which is a file the owner can see
  and `status` reports; it is not a quiet overwrite of a file whose path never changes.
- **An accident**: the loop's own install (issue 20) copying a build over a program the service runs.

What it does not stop: re-pointing the unit; shadowing a tool the daemon finds on `PATH` (`~/.local/bin` is in the
unit's `PATH`); anything an owner's program can do by being the owner. It is a separation of mistakes and a visible
step, not a boundary against the owner's account. (The other layout, `theseusd install --separate`, is a real boundary:
a system unit, the daemon as its own user, a binary at `/usr/local/lib/theseus/theseusd` that the operator cannot
replace or re-point. **This work is not offered there** and the helper never touches that file; see "The helper writes
one directory".)

### What the administrator's step is today, and what it checks

The step the loop prints on a root-owned layout (issue 20, `rsi/join/layout.rs`, `step`) is:

```
sudo install -d -m 0755 /usr/local/lib/theseus/<commit8> && sudo install -m 0755 <build>/release/{theseusd,theseus,theseus-tui,theseus-index} /usr/local/lib/theseus/<commit8>/ && PATH=/usr/local/lib/theseus/<commit8>:$PATH scripts/user-service.sh install --yes && scripts/user-service.sh restart
```

Its checks are two: sudo asks for the administrator's password, and `user-service.sh install` checks that `theseusd` is on
`PATH` and is not a build-tree binary, then writes the unit. **It checks nothing about what the programs are**: the
person at the keyboard decides what to copy. That judgement is what the owner trades for self-sufficiency.

## What is given up

A program running as the owner can now ask the helper too. It can put four programs of its own choosing into a new
`/usr/local/lib/theseus/<commit8>/` with no password. What it could not do before is **have root-owned files in that
directory**; what it could always do (point the unit at its own build) it still can. So the directory is protected by
what the helper checks, and no longer by the administrator's password. Plainly, the new things a program running as the
owner can now do, and the limits on each:

1. Put root-owned, mode 0755 executables in `/usr/local/lib/theseus/<commit8>/`. They are inert unless something runs
   them: **nothing on the machine may run a program from that directory as root or as another user** (the
   administrator's own checklist says so). The helper sets no setuid bit and no other mode.
2. Fill the disk under `/usr/local/lib/theseus`. The count of build directories there is held at 20 (`MAX_BUILDS`).
   At the limit the helper removes its own oldest builds first (issue 114): never a build a running process executes
   (read from `/proc/<pid>/exe`), never a running build's rollback (the newest installed before it; with none
   running, the two newest), never the one being installed, and only a directory it could have made (an eight-hex
   name, opened with no link followed, root's, 0755, holding exactly the four programs, each a root-owned regular
   file). Oldest is by the directory's change time, which only root can move. The room is made only after the new
   copy is checked, so a refused copy removes nothing. It refuses only when nothing is safe to remove, and its words
   offer no way around it. The process list only ever makes it keep more.
3. Choose the directory's name by its commit: only the first eight hex digits of a commit it names. An existing
   directory is never overwritten, so it cannot replace a build the unit already names.

What the helper cannot give: the programs are not run by it (as root nothing the owner supplied is executed), no path,
option or environment is read from the caller, and it writes one directory.

**Who vouches that the programs are the commit's.** The helper cannot prove it. A build stamp in the daemon's image
names the commit (catches a mistake: a stale directory, the wrong build), and an attacker who can write the stamp can
write anything. What vouches is the loop: its own gate, the joined merge's signed commit, and the daemon's rule that it
asks only for a commit its own join row names and that is main's head on the remote at that moment. All of that runs as
the owner. So the helper protects the directory only as far as the owner's account is trusted.

## The helper

`crates/theseus-root-install`, one binary, `theseus-root-install <commit>`. Standard library and `libc` only.

**Inputs it reads.** Its one argument (exactly forty lowercase hex digits; anything else, none, or a second argument,
is refused). Nothing from its environment: it clears it and sets `PATH` to `/usr/sbin:/usr/bin:/sbin:/bin` (it runs no
program, so the variable only closes a door). It reads no file but the staging directory's four files. The paths are
compiled in; a test asserts the real program carries no override.

**The staging directory.** `/var/lib/theseus-root-install/stage`, derived by the helper. Required, walking each
component from `/` with `O_NOFOLLOW`: `/var/lib/theseus-root-install` and every directory above it root-owned and not
group- or world-writable; the stage directory itself a directory (not a link), not group- or world-writable, owned by a
non-root user (the administrator's step makes it the service's user's, mode 0700). It must hold exactly
`theseusd`, `theseus`, `theseus-tui`, `theseus-index`, nothing else.

**What it checks of each file.** Opened with `O_NOFOLLOW` relative to the directory's descriptor; a regular file
(`fstat` on the open descriptor, not the name); owned by the staging directory's owner (so a hard link to a file the
owner does not own is refused); one link; not empty; under 1 GiB; begins with the ELF magic. It is **copied** into a
fresh directory it makes beside the target, from the open descriptor, and every later check reads the copy, which the
owner can no longer change (this closes the race between check and copy: the source is read once, the copy is what is
examined and what is renamed).

**The build stamp.** The copy of `theseusd` must contain the stamp the daemon carries
(`theseus-build-stamp:<commit>:`, `crates/theseusd/src/main.rs`) and every stamp in it must name the commit asked for.
It does not run `--version`: running a program the owner wrote **as root** would hand the owner root. It reads the
bytes. This catches a mistake, not an attacker. The other three programs are only required to be ELF files of the right
names: only `theseusd` carries a stamp today.

**What it writes: one directory.** It creates `/usr/local/lib/theseus/.install-<commit8>-<pid>` (mode 0700, root),
writes the four copies there (0755, root:root, created `O_EXCL|O_NOFOLLOW`), makes the directory 0755, and
`renameat2(RENAME_NOREPLACE)`s it to `/usr/local/lib/theseus/<commit8>`, then syncs `/usr/local/lib/theseus`.
`/usr/local/lib/theseus` must already exist (the administrator's step makes it) and be root-owned and not
group/world-writable. If `<commit8>` exists: identical content in the four files and nothing else means success
("already installed", changes nothing); anything else is a refusal. It never removes a directory it did not just make
(its own temporary one on a failure). It changes no unit, no `PATH`, no other directory and no file of
`/usr/local/lib/theseus` itself, so the `--separate` layout's `/usr/local/lib/theseus/theseusd` is out of its reach (a
commit's eight hex digits cannot be that name).

**What it says.** One line to the system log (`LOG_AUTH`, tag `theseus-root-install`) for each install, each
"already installed", and each refusal, with the reason; and the same line on its stderr. Exit 0 or 1.

**Sudoers.** One rule, `<service user> ALL=(root) NOPASSWD: NOSETENV: /usr/local/sbin/theseus-root-install
[0-9a-f]...[0-9a-f]` (forty classes: the rule's own pattern allows exactly forty hex digits and no space, in addition to
the helper's own check). `scripts/root-install.sh` writes it (with a `Defaults!` line for the program that makes sudo clear the caller's environment, `LD_*` included, which the helper cannot do for itself: the dynamic loader reads them before `main`), and checks it with `visudo -cf` before it is moved into place.

## The administrator's one-time step

`scripts/root-install.sh install` (run by the administrator, with `sudo`; `docs/root-install.md`): it puts the helper in
`/usr/local/sbin`, makes `/usr/local/lib/theseus` and the staging directory (the service's user's, 0700), writes the
sudoers rule, and prints what it did. `scripts/root-install.sh remove` is the reverse and removes nothing it did not
make. Nothing here is run by a runner on any machine; Tabitha does it on the owner's machine with his yes.

## The daemon's side

Code: `crates/theseus-core/src/rsi/join/root_install/` (`offer.rs` the card, `answer.rs` the yes and the run,
`verify.rs` the start after, `unit.rs` the unit's text, `machine.rs` `sudo -n` and the user unit).

`[self] install` is `"ask"` (default), `"auto"`, or `"off"`. A `true` of an older file (written before any helper
existed, when it meant "install where the loop can write the program directory") is kept as a value of its own, `Legacy`:
on a user's own layout it installs as it always did, on a root-owned layout it is `"ask"`, a card, and never `"auto"`;
a `false` reads as `"off"`. **The old boolean never grants the new privilege by itself:** only the explicit word `"auto"`
installs into the root-owned directory with no card, and it is turned on only by a sensitive change with a fresh proof
(a hand edit of the file is the administrator's own act, as any edit of the settings is). It is itself a sensitive setting (`[self]` is on the sensitive list), and `"auto"` is the one that matters
most: it needs a **fresh** second proof to turn on once the proof is wired in (a code typed for that change alone, covered by
no window: `config::sensitivity::needs_fresh_proof` names it, `config_change::proof_seam::needs_fresh` reads it off the
settings a change really changes, and the wiring passes it to `owner_proof::mark(.., fresh)`). It applies on a root-owned layout, that
is, where the user unit's `ExecStart` names `/usr/local/lib/theseus/<hex>/theseusd`. On a user's own layout only
`"auto"` and the legacy `true` install, as `true` did.

After a join on that layout, when the setting is not `"off"` and the helper is installed (`sudo -n -l` says the rule
lets the service's user run it; `health` says so, in `binary.helper`):

- `ask`: the build is made in L1 (as every install builds), and a card is put to the owner: "Install the change Theseus
  joined: <title>, <commit8>?", sensitive, through the same seam as `config.propose` (`config_change/proof_seam.rs`).
  Until the proof is wired in, **no card is made** (it would be refused when answered, and no build is spent on it), and
  the owner is told why, once, with the manual step.
- `auto`: no card; the same run.
- no helper: nothing is installed, and the owner is told the plain step.

**Who may answer the card.** Only the owner himself: Discord's button from his account, his own terminal, the cockpit.
The answer's dispatch (`rpc/confirms.rs`, as for `config_change`'s card) refuses a yes from a process that `peer_proc`
finds to be an agent (Claude Code, Codex, anything with no terminal), on the CLI and on the web socket; the refusal is
recorded and the card keeps waiting. (`approval::owners_alone` does not name the card, so such a process is still shown
its button; pressing it is refused.)
In `auto` there is no card, which is why that setting needs the fresh proof.

**On the yes.** The card's answer settles in one frame, and the install runs as a task off the answer's path:

1. The commit must be one the loop's own `self.joined` row names (the ledger) **and** main's head on the remote after a
   fetch, at that moment. Else: nothing, and a ledger row says which.
2. The start command in force must still be what the card named: the same single program, in a per-commit directory of
   the program directory, not already the new one. **Where the command is set** is found the way systemd composes it
   (`rsi/join/root_install/start.rs`): the unit file, then every drop-in (`theseusd.service.d/*.conf` and the
   type-level `service.d/*.conf`) of the user manager's unit path, sorted together by file name; an `ExecStart=` with
   nothing after it clears what came before; the commands left at the end are what runs, and Theseus changes the one
   file whose line is the only one left. Directories read, highest priority first: `$XDG_CONFIG_HOME/systemd/user.control`,
   the runtime `user.control`, `transient` and `generator.early`, `$XDG_CONFIG_HOME/systemd/user` (`~/.config/systemd/user`), each
   `$XDG_CONFIG_DIRS/systemd/user`, `/etc/systemd/user`, the runtime `user`, `/run/systemd/user`, the runtime
   `generator`, `$XDG_DATA_HOME/systemd/user`, each `$XDG_DATA_DIRS/systemd/user`, `/usr/local/lib/systemd/user`,
   `/usr/lib/systemd/user`, the runtime `generator.late`. The user's own are the two under `$XDG_CONFIG_HOME` and the one
   under `$XDG_DATA_HOME`. **A winner anywhere else is refused**, with the file named and plain words (it belongs to the
   administrator; it is gone at the next boot; it is a link; this user cannot write it), before a card, a build or the
   helper: a line written in another place would not be the one that wins. A start command that is not a single plain
   absolute path (a `-` or `@` prefix, a quote, a `%h`, two commands left) is refused the same way. This is the one
   machine on which this was found (2026-11-18): the unit and a drop-in that clears and sets the command (the documented
   way to give the service its own arguments) both named the old build, the drop-in won, and the first install changed
   the unit's line, which did not.
3. The programs the join's L1 build made are copied into the staging directory, and the helper runs through `sudo -n`.
   A refusal ends the install with nothing changed. The staging directory is emptied as soon as the helper has answered, copied or refused (`Helper::unstage`), so no program of the owner's is left there; and the next stage replaces whatever is there whole, so a leftover of an earlier commit never meets the helper's check of what the directory holds. The program the helper made is then checked: a plain file of root's in a
   directory only root writes.
4. The memory of the install is written to the **store** (META `self.install.pending`): the commit, the program the
   service ran, the file that held the start command and its text as it was. Then that file is written with its one
   program changed and not a byte else (the line's arguments, its spacing, the clearing line and every other line stay,
   and so do the file's permissions). (The brief said "by the same code the setup's install uses": re-running
   `theseusd install --user` from the transient unit would rebuild the whole unit from that unit's environment and
   could change its `PATH` and flags, so only the program path is changed, with a test that the rest is untouched.)
   **Then systemd is asked** (`systemctl --user daemon-reload`, then `show -p ExecStart`): unless it will run exactly
   the new program, nothing is restarted, the file is put back, and the install ends saying what systemd said instead.
5. A transient `systemd-run --user` unit, whose script is its argument (no file is written for it and none read back),
   checks once more, just before it restarts, that systemd will run the new program (else it goes back without
   restarting onto it), restarts the service, waits up to four minutes for the new daemon's confirmation, and otherwise
   writes the file's old text back (embedded in the script, from the store's copy, with the file's permissions) and
   restarts once more. A restart that fails goes back at once. At most two restarts, onto the build and back; never a
   loop. **The script reaches systemd in one line.** `systemd-run` names a transient unit by its command line unless it is
   given a `--description`, and systemd 249 (the owner's) writes that description into the unit's `[Unit]` section with
   its newlines, then reads the file back line by line at its next reload: on the machine above, the script's lines were
   read as settings of the unit ("Missing '=', ignoring line", "Unknown key name 'signal'") and "the command vanished
   from the unit file". So the description is given (a fixed sentence and the commit's first eight digits), and the
   script is passed as base64, which has no newline, quote, `$`, `%` or `;`, to a fixed command that decodes and runs it
   (`bash -c 'eval "`echo <base64> | base64 -d`"'`, built in `machine.rs`, `restart_argv`). Nothing is written for it:
   a file for the restart could be replaced by the owner's other programs, and a job cannot replace an argument.
   What is not closed: a program running as the owner can still change the start command between the last check and
   the restart, as it could always point the unit anywhere (the first section); the checks narrow that to moments.

**The start after.** The daemon that finds the install's record and is the build it names waits up to two minutes for
health (it serves its socket, its store is open, and the index tender is off or not `down` or `stalled`), writes the
confirmation, records `self.root_install` `verified`, and only then does the join's notice say "installed and running"
(`self_installed_as` holds back while an install of that commit is pending). The daemon that finds the record and is not
that build says the install went back, once. Every step is a `self.root_install` ledger row.

**The commands in the terminal** (issue 175). `~/.local/bin/theseus` and its three siblings are often links into
`/usr/local/lib/theseus/<commit8>/`. The daemon that confirmed itself points such links at its own build, after the
confirmation and never before, so a build that does not come up never had them; the daemon that finds itself put back points
them at itself too, for an install cut off in between (`rsi/join/root_install/commands.rs`). A name moves only where it is a link
to the program of that name in a build's directory; anything else there stays, is in the row (`commands_left`) and at the end of
the owner's notice. The CLI compares its own commit with health's (`crates/theseus/src/same_build.rs`) and says when they differ.

**Nothing the daemon trusts lives where a tool can write it.** Which commit, which program ran before, and the unit as it
was are in the store; the commit joined is the ledger's; the card's arguments are the question's. The one file kept,
`<state>/store/self-install/confirmed`, is the new daemon's go-ahead for the script; it is inside the store directory the
floor holds (no tool reads or writes it, as with `config_change`'s copies), a test holds that, and a test plants files
under the old place and shows they change nothing. The staging
directory's content is user-writable by nature, which is why the helper copies from open descriptors and checks the copy.

## What a reviewer should hunt for

Assume a program running as the owner that wants the daemon to run code of its choice: anything this branch gives it it
did not have (above); any input to the helper it controls beyond the staging directory's content; a race between check
and copy; a path component it can replace; the helper writing anywhere but its one directory; a sudoers rule that allows
more than the one program; the daemon installing a commit its loop did not join; a rollback that can be steered.
