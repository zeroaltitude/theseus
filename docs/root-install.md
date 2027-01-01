# Letting Theseus install what landed

Read this only if the daemon runs from a directory that only the administrator can write, the way
[user-service.md](user-service.md)'s unit does after you install a build by hand into `/usr/local/lib/theseus/<commit>/`.
Without a step from the administrator, Theseus can land a change on `main` and cannot make it the build that runs. It tells you
so. This page is the one-time step that lets Theseus install what `work.land` put on main
([design/landing.md](design/landing.md)).

## What it gives up

Read this first. The service is a **user** unit: its file is yours, and restarting it asks for no password. So a program running
as you could always point the service at any program of its choice.

What the root-owned directory protects:

- the programs that the unit names cannot be replaced in place, and neither can the three beside them;
- a changed build is a changed unit, which you can see. It is not a quiet overwrite of a file whose path stays the same;
- an install cannot copy a build over a running program by accident.

It is no boundary against your own account. `theseusd install --separate` is one: the daemon runs as its own user there. The helper is
not offered there, and never touches that layout's file.

After this step a program running as you can also put root-owned programs into that directory without the administrator's
password. The directory is then protected by what the helper checks (below), and no longer by the password. What is new:

- **Programs of root's, mode 0755, in `/usr/local/lib/theseus/<commit8>/`.** They do nothing unless something runs them. The helper
  sets no setuid bit.
- **Disk space there.** The helper keeps twenty builds at most.
- **The name of the directory**, by the first eight digits of a commit. One that exists is never overwritten.

## What it installs

`scripts/root-install.sh install --user NAME --helper FILE`, run by the administrator with `sudo`, once. `NAME` is the
user the service runs as; `FILE` is the helper built from this checkout (`cargo build --release -p
theseus-root-install`, then `target/release/theseus-root-install`; read it and the script before you run them). **Build
the helper and run the script from a checkout the service user cannot write**: the script runs as root, and a program
that could swap the helper's file between the script's check and its copy would have root through the rule. The script
checks the copy it installs, and makes its sudoers temporary file in `/etc/sudoers.d`, but a file the owner can write
while you run it is still the owner's.

| Path | What | Owner and mode |
|---|---|---|
| `/usr/local/sbin/theseus-root-install` | the helper, the one program the rule allows | root, 0755 |
| `/usr/local/lib/theseus` | where the builds go (made if missing) | root, 0755 |
| `/var/lib/theseus-root-install` | the helper's own directory | root, 0755 |
| `/var/lib/theseus-root-install/stage` | the only place the helper reads programs from | `NAME`, 0700 |
| `/etc/sudoers.d/theseus-root-install` | one rule (below), checked with `visudo -cf` before it is written | root, 0440 |

The rule:

```
Defaults!/usr/local/sbin/theseus-root-install env_reset
NAME ALL=(root) NOPASSWD: NOSETENV: /usr/local/sbin/theseus-root-install [0-9a-f][0-9a-f]... (forty classes)
```

(The `Defaults!` line is not a rule: it makes sudo clear the caller's environment, the loader's `LD_*` variables
included, for this program, as it does by default.)

It lets `NAME` run that one program as root with no password, with a commit of exactly forty lowercase hex digits as its
only argument (sudo's own pattern, besides the helper's check), and with no environment of its own (`NOSETENV`).
`scripts/root-install.sh --dry-run install ...` prints every command and changes nothing; `check` says whether it is
all there; `sudo -n -l`, run as `NAME`, shows the one rule.

## What the helper does, and cannot do

`theseus-root-install <commit>` reads the four programs (`theseusd`, `theseus`, `theseus-tui`, `theseus-index`) from the
staging directory, and nothing else, and copies them into `/usr/local/lib/theseus/<first eight digits of the commit>/`
as root-owned 0755 files, by a temporary directory beside it and a rename. It refuses a staging directory that holds
anything else, a link, a file that is not a program or is not the staging user's, a program whose build stamp does not
name the commit, and an existing directory whose content differs (it never overwrites). It runs none of the programs. It changes no unit, no `PATH` and no other directory. One line goes to the
system log for each install and each refusal (`journalctl -t theseus-root-install`).

It copies from the open files and checks the copy, so a file that is changed meanwhile changes nothing. It reads the build stamp
out of the copy's bytes and never runs a program to ask it: that would run the owner's program as root.

**Room.** At twenty builds the helper first removes its own oldest ones. It never removes a build that a process runs, the one installed
before that (the way back), or the one being installed. It touches only directories that it could have made. It refuses when nothing is
safe to remove.

It cannot prove the programs were built from the commit: the build stamp catches a mistake, not an attacker. What vouches for them is
main's gate and the signed merge, which both run as the owner. Theseus asks the helper only for a merge that main holds.

**Nothing on the machine may run a program from `/usr/local/lib/theseus/*/` as root or as another user.** The helper
puts root-owned executables there on the owner's word alone.

## What the daemon does

Code: `crates/theseus-core/src/landing/install/`.

1. It builds the merge, stages the four programs, and runs the helper through `sudo -n`. The staging directory is emptied as soon as the
   helper has answered. A refusal ends the install with nothing changed.
2. It writes down in the store what ran before and the start command as it was.
3. It changes the program's path in the start command, and nothing else in that file.
4. It asks systemd what it will run. If that is not exactly the new program, the file is put back and nothing restarts.
5. A unit of its own restarts the service and waits up to four minutes for the new daemon's word. The new daemon gives it once it serves its
   socket and the index tender is well, within two minutes.
6. Without that word, or when the restart fails, the unit puts the old file back and restarts once more. At most two restarts, never
   a loop.

The unit's script is its argument and not a file, so no other program can change it. The word is a file inside the store's directory, where
no tool writes. Each step is a `self.root_install` row in the ledger.

**What is not closed:** a program running as you can still change the start command between the last check and the restart, as it always
could.

**Where the start command is.** systemd reads the unit file, then every drop-in (`theseusd.service.d/*.conf` and
`service.d/*.conf`), sorted together by file name. An `ExecStart=` with nothing after it clears what came before. Theseus
changes the one file whose line wins, and writes only the user's own files. It does not install, says which file and why, and leaves
what runs as it is, when the winning line:

- stands in the administrator's directories (`/etc/systemd/user`, `/usr/lib/systemd/user`) or in a runtime directory;
- is in a link, or in a file you cannot write;
- is not one plain absolute path (a `-` or `@` prefix, a quote, a `%h`, two commands).

**The commands in your terminal.** Links in `~/.local/bin` that lead into `/usr/local/lib/theseus/<commit8>/` are pointed at the new build
once it has come up healthy, and never before. A file of yours, or a link that leads elsewhere, stays.

## Turning it on

Write `install = true` in `[landing]` and restart. If you ask Theseus to turn it on, he needs a fresh code from your authenticator app. From then
on each change that lands is installed with no card. With `false`, the default, a change lands on main and you install it yourself
([setup.md](setup.md#a-root-owned-install)). `theseus health` says whether the helper is installed.

## Taking it away

```
sudo scripts/root-install.sh remove
```

It removes the rule, the helper and the helper's own directories (only if empty: a staged program is kept and named),
and keeps `/usr/local/lib/theseus` and every build in it, because the service may be running from one. After it, a change still
lands on main, and you are told that it is not live and why.

## By hand

The whole of `install`, for the administrator who reads before running (replace `NAME`):

```bash
sudo install -d -o root -g root -m 0755 /usr/local/lib/theseus /var/lib/theseus-root-install
sudo install -d -o NAME -g "$(id -gn NAME)" -m 0700 /var/lib/theseus-root-install/stage
sudo install -o root -g root -m 0755 target/release/theseus-root-install /usr/local/sbin/theseus-root-install
{ echo 'Defaults!/usr/local/sbin/theseus-root-install env_reset'
  printf 'NAME ALL=(root) NOPASSWD: NOSETENV: /usr/local/sbin/theseus-root-install %s\n' \
    "$(printf '[0-9a-f]%.0s' $(seq 40))"; } > /tmp/theseus-root-install.sudoers
sudo visudo -cf /tmp/theseus-root-install.sudoers && sudo install -o root -g root -m 0440 /tmp/theseus-root-install.sudoers /etc/sudoers.d/theseus-root-install
```

## For a review of this code

Assume a program running as the owner that wants the daemon to run code of its choice. Look for what this gives it that it did not
have: an input of the helper beyond the staging directory's content; a race between check and copy; a part of a path that it can
replace; a write outside the one directory; a sudoers rule that allows more than the one program; an install of a commit that main
does not hold; a way back that can be steered.
