# An unused build folder of Theseus's own is not held

The reversibility layer (`undo.v4`; [undo-v1.md](undo-v1.md)) holds a removal that would lose what nothing holds a copy
of. A cargo build folder loses nothing, but `undo_regen`'s closed table knows one only as `target` beside a
`Cargo.toml`. Theseus keeps its own beside each other under one directory, so removing an old one was held each time.

The owner, 2026-12-30: "1. yes", to "may I teach it to recognise my own unused build folders". On 2026-12-31 a full build
disk stood for hours behind one open root shell, which could not be looked into and so held every folder; his rule since
is that what can be built again needs nobody's yes, and the daemon removes finished folders by itself ("Room", below).

The code is `crates/theseus-core/src/toolrun/own_builds.rs` (the call), `own_builds/shape.rs` (is it cargo's) and
`own_builds/procs.rs` (is it used), `own_builds/room.rs` (room), called from `ToolRuntime::judge_reversibility` right after the judge's answer.

## The setting

`[judge] build_root` names the directory; unset, which is the default, nothing changes. No existing setting named such
a place (`<state>/self/builder` is the self loop's, and `[tools] roots` are whole workspaces). Every session is told it
(`session_block::builds`): one folder for a branch and all that is done on it.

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

A program that cannot be looked into (root's, another user's) holds the folder where its command line names it. Otherwise
it is passed over, and the decision's record and its notice say how many were: if it did use the folder, it builds again.
A look that has not ended in 30 seconds, or in 35 where one read does not come back, leaves the hold.

## Room

`[self] min_free_gb` (40) is kept free on every disk a build writes to.

- **A self build** starts only where `<state>/self` and every folder in it, each perhaps a mount of its own, have that
  much (`rsi::capacity::places`). Only the trees' disk was read before: on 2026-12-31 nine builds started with 8 GB free
  where they wrote.
- **A conversation's build** that works on the build folders' disk, or names them, is not started under the line; the
  answer says the figure and to try again.
- **Under the line the daemon removes folders under `build_root`** (`Core::clear_old_builds`, from the heartbeat's timer,
  on a thread of its own), the one written in longest ago first, until twice the line is free. Each must pass the same
  look, and nothing may have been written in it for an hour, since a branch between two builds has no program running. A
  folder is renamed `.removing-<name>` first, so that a build that starts meanwhile makes a new one and a removal a stop
  cut off is finished by the next pass that finds the disk short. The pass holds no store, so a shutdown does not wait. The `disk.cleared` row says what went and why the others stayed; a pass that
  could remove nothing is made again after ten minutes, and has no second row.

## What remains

- **The gap.** The look is after the judge's answer and before the order, the job's start and `rm`. A build that starts
  in between, one of the same response included, loses its folder under it; that costs a rebuild. Where the call then
  waits for the owner's approval, the gap is as long as his answer.
- **In the gap a path may change.** A link put in the folder's place is removed as a link; another directory put there is
  removed whole. Only a program of the daemon's own user can do that.
- **A program that cannot be looked into could be using it.** The count is all that shows it.
- **A thread** that left its program's file table or directory (`unshare`) is not looked at apart.
- **"In use" is a running program.** A lane between two builds has none, so its folder reads as unused; the daemon's own
  removal waits an hour for it, a removal by hand does not.
- **A file put by hand** in a unit's own output under a name cargo would give it, in `examples`, or in `incremental` is
  not told from cargo's.
