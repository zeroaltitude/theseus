# The self loop without a sandbox, and items as open problems (issues 96 and 99)

The owner's decision of 2026-12-09, in his words: "(1) no more sandbox for self improvement builds; (2) no more
guidance on what NOT to do to fix a problem, but an open world problem with a fix or a feature, that theseus has
full power to run itself". This is what was built for it, what stays and why, and the one trade the owner is asked
to make.

## What went wrong

- **The loop's builds ran in L1**, a different machine from the one its code runs on. L1's user namespace maps the
  daemon's uid alone, so root's files show as the overflow uid (65534); its pid namespace hides the machine's
  processes; its `/tmp`, devices and network are its own. Nine of main's sudo tests (the shell and sudo must be
  root's) failed there and nowhere else, and so did a process-listing test that races its own child. Each self gate
  carried them as reds, the loop filed a "Base red" item for each, and tried each for about half an hour and $7.
  None could go green, and one try loosened `sudo::program`'s root check to fit the view.
- **Each item told the loop what it may not do.** The fixer was held to the item's subject test, kept off the keel
  table's paths and the loop's own code, and refused when main's keel guard flagged its commit alone. The prompts
  carried the rules as a numbered list. Fixes ended as "not a fixer's to edit" while the fault was in front of it.

## What runs where now

**The loop's builds, tests and gates run on the machine, as the daemon's user** (`rsi/launch.rs`, which replaces
`rsi/jail.rs`; `theseus_kernel::machine_run`): the branch's gate, its tests, the planted revert, the second look,
the base-red run, the join's count, the merge's gate and the install's build, in the loop's own clone, worktrees and
build trees, under the budget, the capacity guard and the kill switch, as before. The command leads a session of its
own; at its end what it left in its session is killed, and at its limit or the daemon's stop its tree is stopped
first. Nothing asks first whether L1 can run.

**The builder's and the fixer's own commands run on the machine too**: `proc.run` without `sandbox: true`, with the
item's build folder as cargo's target and temporary directory (it was their one writable place in L1). The brief no
longer sends them to the sandbox; a call that asks for it still gets L1.

**What L1 gave that is gone**: the user and pid namespaces, the view built from nothing, the overlays, the network
cut, seccomp, the limits, the facility grants (`Facilities` is kept in `theseus-sandbox`, unused, with what was
measured of it) and the withheld test set.

## What stays between branch code and the owner's authority, and why it must

A branch's code is written by a model and run by the gate before anyone has read it. The daemon's socket answers for
the owner (`peer_proc`: "a light guard ... the boundary is the DM's card and L1"), the config file sets the budget
and `[self] install`, the vault's daemon and the signing door sign, the multiplexers type into the owner's panes,
and WSL's interop runs Windows programs as him. A build that reached any of them could resume the kill switch,
answer for the owner, raise its own budget, or run as him outside every check. So the self build runs under the
**light mask** every shell command of the daemon's already runs under (`theseus_kernel::mask`): the floor, the
daemon's socket, the vault's daemon, the multiplexers, the doors out and the other agents' credentials are covered.
Beside it (`Sandbox::self_build_mask`):

- **no signing door**: a build signs nothing; the loop's commits are the daemon's own;
- **cargo's publish token and `~/.aws` are covered**, as L1 hid them;
- **the loop's git directory and main's gate are read-only** (`MaskSpec::read_only`, new in the kernel's mask). The
  daemon's own git runs in the clone after the build, outside every mask, and reads the clone's config, refs and
  replace refs; the next gate runs main's frozen copy of `scripts/gate.sh`. A build that could write either would
  choose what the daemon runs and what the next gate judges with. L1 held this by overlaying the repo;
- **of the loop's own directory (`<state>/self`) only the build's tree, its build tree and its packages are shown**
  (nested veils): never another item's tree, the gates' logs (which the base-red split and the reports read), the
  reports, the review scratch or the install scripts;
- **the caches later runs share are overlays of the run's own** (`MaskSpec::overlay`, review round 1's B2): cargo's
  home (its tools such as `cargo-nextest`, its config, its registry's sources), npm's cache, the bench history and
  the packages the pipeline fetched take the build's writes in a scratch directory of the run's build tree, and
  keep none, as L1's overlays did; a directory whose overlay cannot be mounted is shown read-only instead;
- **what the daemon or a later run trusts is read-only** (B1, B2): the toolchains (`~/.rustup`, the pinned node),
  the directory the daemon's own program is in, and git's user configuration as the daemon's git reads it
  (`GIT_CONFIG_GLOBAL`, else `~/.gitconfig` and the XDG `git/` directory, and every file their includes name; a
  missing one is made empty first, so a run cannot make one).

**Links and ancestors** (review round 2): a mask protects what a link leads to, never the link. So the daemon
records, at the loop's first run, every link met while resolving each of those lookup paths (a chain of links link
by link, and git's configuration with every file it includes, read as git reads a value, comments and quotes
included), and before and after every run, before every self command and before every git call of its own in a self
tree it puts back any that changed (what was put there is moved aside, never removed) and fails that run, saying so
(`sandbox::keep_links`). Every directory between the home and a protected path is held in place (`MaskSpec::pin`), so
none can be moved away with its cover and another put in its place. A missing shared cache, and a missing file git's
configuration includes, is made first, so a run cannot make one for the next.

A run ends whole (B3): **where the daemon's cgroup is delegated** (the owner's install), the command moves itself
into a cgroup of the run's own before its exec, then sees every cgroup read-only (so no process of it can move itself
out or make one below), and its end (exit, limit or the daemon's stop) stops every process in it, whatever tree,
session or environment it left; a run that leaves anything alive fails; a command that cannot be moved there does not
start. Without
delegation (a test, a daemon outside such a unit) the end finds what is left by the session, the tree and a mark in
the environment; a process that left all three and cleared its environment is not found there. A clocked run reads
its output for at most five seconds past its end, and then its readers stop and their pipes close.

A self session's own commands (the builder's, the fixer's, a review's) get the same kind of mask
(`own_tree::command_mask`): the loop's git directory, the shared caches and the trusted inputs read-only (its cargo
and npm use caches in its build folder), and of the loop's directory only that session's tree, build tree, build
folder and review scratch.

**What a run can still write that outlives it**: the rest of the daemon's user's home (a file a later program of the
owner's reads at its start, a helper a git credential setting names, a dotfile), as any shell command of the
daemon's can. The review reads what a branch's code does; nothing here watches it.

## The trade the owner is asked to make

Covering a path needs a mount namespace, and an unprivileged daemon can make one only inside a user namespace of its
own, where every uid but its own is unmapped: **root's files show as the overflow uid under any mask**. Measured on
this host: `unshare --user --map-current-user --mount stat -c %u /bin/sh /usr/bin/sudo` prints `65534 65534`; without
the namespace, `0 0`. So:

| | root's files | the floor, the socket, the git directory |
|---|---|---|
| L1 (until issue 96) | 65534 | hidden |
| the light mask (now) | 65534 | hidden |
| no mask | 0 | reachable by branch code |

What this lane does: the process-listing test is fixed (it waits for its child's `exec`), and it passes on the
machine. The nine sudo tests still fail in the loop's run, as they fail under every shell command of the daemon's,
and the loop's base-red items for them stay open. The choices, each the owner's:

1. **Keep the light mask** (as built): the floor stays hidden; the nine sudo tests stay red in the loop's own gate
   (they pass in every lane gate and on the machine).
2. **No mask for builds**: root's files show as root and the nine pass; branch code then holds the owner's authority
   (the socket, the config, the multiplexers, interop) for as long as its gate runs. Reviewed, gated and joined code
   would still be the only code that reaches main.
3. **A root-run cover**: the build's mask made in a mount namespace of the init user namespace by a small root helper
   (as `theseus-root-install` is for installs), then the uid dropped to the daemon's. Both properties hold; it needs
   a privileged helper and the owner's yes.

## The loop's runs are watched (issue 99)

The owner's decision of 2026-12-09: whether the loop's runs holding his authority is a problem is to be
**observed**, not only guarded in advance. So every run of the loop's own is watched, whatever view it runs in.

**What is watched** (`rsi/watch.rs`; each run of the loop's own carries a mark, `THESEUS_RUN_MARK`, and where the
daemon's cgroup is delegated a cgroup of its own, by which the daemon finds its processes; the daemon looks every two
seconds from outside the run):

- **each run's ledger row**, `self.run`: what it ran (gate, merge gate, tests, planted revert, count, install build,
  or a session's command), in which tree and branch, under which budget (the day's spend and line, the branch's), the
  view (`rsi::watch::VIEW`), its exit and seconds, and everything it was seen to reach outside its tree;
- **told to the owner at once**, an Alert in his DM through the outbox (once a run and reach): a run that changed the
  daemon's config, the loop's clone (its config, hooks, `info/`, main's and origin's refs, replace refs), git's own
  configuration as the daemon's git reads it (the system's and the user's files and every file they or the clone's
  config include: a signing program, a hook path), main's frozen gate scripts, or a keel file in its tree (main's
  guard's hold, read from `origin/main`: its `KEEL_FILES`, every file under the directories it holds whole, and the
  tree's `scripts/gate.sh`; a self session's command in an item's tree is looked at the same way), or whose process
  reached the daemon's socket and read as the owner;
- **recorded only**: the daemon's socket reached as a job, a signing program (`gpg`, `ssh-keygen`, `op`, ...) or a
  network program (`curl`, `ssh`, `gh`, ...) running, a TCP connection off the machine;
- **the weekly digest** says how many builds, tests and gates ran, how many of the sessions' commands, what each kind
  of reach was and how often, and which runs were told.

A run's first look is taken before it starts (a session's command before its wrapper is launched). What the daemon
itself writes while a run is live is its own, and only that: its config write (said before it is made), and of a git
call of its own that succeeds, what that command writes (a fetch, origin's refs; `config`, the clone's config; a
commit or merge, main's and origin's refs; never a hook, `info/`, a replace ref or git's user configuration), are
recorded thing by thing with what they left there. A run's look takes a changed thing as the daemon's only when it
holds exactly what the daemon's latest write to it left, and that write then excuses nothing again: a run that puts
back an older value the daemon once wrote is the run's. A read of the daemon's, and a failed call, excuse nothing.
What is still ambiguous: a run that writes the very thing a concurrent daemon command writes, to the value that
command leaves, in the same moment. **What the watch is not:** a guard. Nothing is stopped or put back by it. It sees what a build
does in the ordinary course, not what code that sets out to hide does: a change made and undone between two looks; a
process that clears its environment, leaves the run's cgroup and is re-parented; a read (of the sealed sets, of a
secret) that leaves no trace in a file or a connection; a run that stops the daemon or rewrites its store. That is the
trade the owner took; the rows are the evidence for whether it was a good one.

## Items are open problems

The text the builder and the fixer receive states what is wrong or wanted, the evidence, and how anyone would know it
is done (`backlog::DONE`, `backlog::base_red::objective_of`, `backlog/filed.rs`), and holds no list of what not to
do. The builder's brief (`backlog/brief.rs`) says how a change is checked, as facts it can check first, and that it
has the whole tree, tests and the gate's own scripts included. The fixer's prompt (`join/fix/turns.rs`) is the
failure, the whole tree, what done is, and what reads its change after it. The fixer's scope bounds are gone: the
`tests` bound (the subject-test-only rule, the narrow line rule, the inline-test regions, a base red's scope), the
`guarded-path` bound (the keel table's paths and the loop's own judge) and the fixer-side keel guard run.

## What stays, because it is what makes the output trustworthy

- the independent review on a model other than the builder's, and the fixer's approver (the builder's model reads the
  fix alone; nobody approves their own work);
- main's gate, through the door, and its verdict;
- signed commits: only Theseus commits, and signs, what a builder or fixer leaves (`bounds::State`, `history`);
- the keel at the join (`join::keel`: its classes and main's guard over the whole branch), which holds a weakened
  test, a raised limit or a keel file for the owner's signed acknowledgement, a fixer's as a builder's;
- the budget and the kill switch, and `[self] install` for what may be installed;
- the fixer's `size` bound and its one fix per point: the owner's `[self_fix]` settings.

Where one of these blocks an honest fix, the loop says so and the owner is asked: the brief and the fixer's prompt
both say it ("a fault that needs one of those, say so").

## Base reds close on their own

The nightly read closes an open base-red item, done and remembered nowhere, once a join after the item's last
sighting ran main's whole suite on its merge and recorded no base red for its test (`backlog::base_red::cleared`;
review round 1's B4). Only a join is evidence about main: a branch's own green gate is a change nobody has read, and
may never join. The join's row says whether its gate's suite was whole (`numbers.suite: full`, from the gate's own
final `suite set: FULL` line, with nothing in its log saying a filter applied, a mismatch or a withheld set), and which tests it
found red on its base (`numbers.base_red`). The night's note says what closed; the same test red again files afresh. Tested on the recorded shape of the 2026-12-09 gates
(`rpc/tests_self_backlog/base_reds_clear.rs`).

## The digest

A week with builds says where they ran (on the machine, under the light mask, no L1), how many tests its gates found
red on main the same way, and how many base-red items closed (`rsi/digest/outcomes.rs`).
