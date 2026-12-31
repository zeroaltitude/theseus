# An unused build folder of Theseus's own is not held

The reversibility layer (`undo.v4`; [undo-v1.md](undo-v1.md)) holds a removal that would lose what nothing holds a copy
of. A cargo build folder loses nothing, but `undo_regen`'s closed table knows one only as `target` beside a
`Cargo.toml`. Theseus keeps its own beside each other under one directory, so removing an old one was held each time.

The owner, 2026-12-30: "1. yes", to "may I teach it to recognise my own unused build folders". On programs that cannot
be looked into he chose, the same day, "Pass over a short named list" and "Ignore programs that can't open the folder".

The code is `crates/theseus-core/src/toolrun/own_builds.rs` (the call), `own_builds/shape.rs` (is it cargo's) and
`own_builds/procs.rs` (is it used), called from `ToolRuntime::judge_reversibility` right after the judge's answer.

## The setting

`[judge] build_root` names the directory; unset, which is the default, nothing changes. No existing setting named such
a place (`<state>/self/builder` is the self loop's, and `[tools] roots` are whole workspaces). It is in `[judge]` because
it loosens a judgment, and a change to that table takes the owner's card and a code.

## What is recognised

A **hold** becomes `reversible`; `irreversible_final` still raises the call to the owner, every refusal ran before, and
the judge is asked as before. All of this must be found, by code, from the filesystem:

- **The call** is the system's `rm` as a `proc.run` argv, no `env`, known flags (`own_removals::rm_paths`), every operand
  a direct child of the root. The root itself, anything deeper, a `..`, a `/` at the end, a shell line, steps, or
  one operand that is something else: held, and the hold's words say how it may be written. A self session's calls are not
  read here: [self-own-removals.md](self-own-removals.md) is its rule.
- **The folder** is a real directory of the daemon's user on the root's filesystem, with nothing mounted in it, and the
  root is reached through no link. Its first two levels hold only what cargo or nextest makes, from a closed list: the
  `.rustc_info.json`, at least one profile with `.fingerprint` and `deps`, hashed names in them, and programs that are
  links to those or have cargo's `.d`. An empty `tmp` is allowed, a used one is not. In the whole tree there is no `.git`,
  no socket or other special file, no link that leads out of the root, and nothing unreadable.
- **No running program uses it**: working directory, root, program, open files and mapped files (each by path and by
  inode, so another view of the disk is seen too), mounts, command line, and environment (any variable that names it, and
  cargo's own three resolved through links and from the program's directory).

A program that cannot be looked into holds the folder and is named, with two exceptions, neither when its command line
names the folder, something in it or a directory it is in:

- the closed list in `procs.rs`, matched by name, user **and** control group, so a listed name in a container, under
  another user, or as a job of `cron`'s does not pass. Two things about the daemon's own user, both found in review:
  the kernel closes a program of the same user to a reader with fewer capabilities, so `systemd --user`, which holds
  `CAP_WAKE_ALARM`, is passed over by its exact unit; and `gpg-agent`, `ssh-agent` and `op` are passed over inside a job
  of Theseus's own too, whose user namespace maps that one user to itself (a test run starts such agents). A container
  that maps anything else still holds;
- a login's program with no privilege, in no container, whose user a directory on the way refuses, read from the
  permissions at each look. An access list on that directory, or another mount of the disk, is a no.

The decision's record and its notice say how many of each were passed over. A look that has not ended in 30 seconds, or
in 35 where one read does not come back, leaves the hold.

## What remains

- **The gap.** The look is after the judge's answer and before the order, the job's start and `rm`. A build that starts
  in between, one of the same response included, loses its folder under it; that costs a rebuild. Where the call then
  waits for the owner's approval, the gap is as long as his answer.
- **In the gap a path may change.** A link put in the folder's place is removed as a link; another directory put there is
  removed whole. Only a program of the daemon's own user can do that.
- **A listed program, or a login shut out only since it opened the folder, could be using it.** Nothing shows it.
- **A thread** that left its program's file table or directory (`unshare`) is not looked at apart.
- **"In use" is a running program.** A lane between two builds has none, so its folder reads as unused.
- **A file put by hand** in a unit's own output under a name cargo would give it, in `examples`, or in `incremental` is
  not told from cargo's.
- **No look has yet been seen to pass on the installed daemon.** One cannot be made from a job: there every program
  outside its user namespace is closed. The first removal after `build_root` is set is the live check, and a hold there
  names the program that stopped it.
