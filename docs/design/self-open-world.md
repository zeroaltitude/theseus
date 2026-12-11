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

## Bare, and watched instead of guarded (issue 99)

The owner's decision of 2026-12-09, after issue 96 kept a light mask over the loop's runs: the loop should have full
power, and he is comfortable with branch code holding his authority while it runs ("you yourself act as me all the
time and it has been awesome"); whether that is a problem is to be **observed**, not guarded in advance. So the
loop's builds, tests and gates (every run through `rsi/launch.rs`: the branch's gate, its tests, the planted revert,
the count, the merge's gate, the install's build) run **bare**: on the machine, as the daemon's user, with no
namespace and no mask (`theseus_kernel::machine_run`). A self session's own commands (the builder's and the fixer's
`proc.run`) keep the light mask every job has, as the ruling that the sealed set is out of reach of every job asks,
and are watched as the loop's runs are. Every other job keeps the light mask too.

**Why the mask came off.** An unprivileged mask needs a user namespace of its own, and there every uid but the
daemon's is unmapped: root's files show as the overflow uid. Measured on this host: `unshare --user
--map-current-user --mount stat -c %u /bin/sh /usr/bin/sudo` prints `65534 65534`; without the namespace, `0 0`. So
nine of main's sudo tests (the shell and sudo must be root's) failed in the loop's own gate under the mask, as under
L1, and passed in every lane gate and on the machine; their base-red items could never close. Bare, root's files are
root's, and the nine pass in the loop's run: `rsi::tests_launch::mains_sudo_tests_pass_in_a_self_run` runs them from
the core's test binary through the daemon's own launcher (`Launcher::run_blocking`, the path every self gate, test
run, planted revert, count and install build takes), and the gate runs that test on every change. Their base-red items
close at the next nightly read after a join whose gate ran main's whole suite (below).

**What branch code can reach while it runs, now:** everything the daemon's user can: the daemon's socket (which
answers for the owner where its peer reads as his), the config file (the budget, `[self] install`), the signing agent
and the vault's daemon, the work hosts' agent (`<state>/hosts/agent.sock`, which holds the hosts' key), the owner's
multiplexers and WSL's interop, the network, the store and the sealed sets, the loop's clone, main's frozen gate and
the rest of the home. The work hosts' design (`work-hosts.md` §5.4) keeps the light mask for every exception Theseus
grants a job; the loop's own runs are the owner's later, separate decision (issue 99), and are bare.

**What is still held**, because it is what makes the loop's output trustworthy and none of it rests on the mask:

- the independent review by a model other than the builder's, and the fixer's approver;
- main's gate, through the door, and its verdict (main's frozen gate script is checked against main's blob before
  every gate and written again when it differs, `Place::main_script`, so a run cannot leave the next gate a changed
  copy);
- signed commits: only Theseus commits, and signs, what a builder or fixer leaves;
- the keel at the join (main's guard over the whole branch), which holds a weakened test, a raised limit or a keel
  file for the owner's signed acknowledgement;
- the budget and the kill switch (`theseus self halt`), and `[self] install` for what may be installed.

**What is watched** (`rsi/watch.rs`; each run of the loop's own carries a mark, `THESEUS_RUN_MARK`, and where the
daemon's cgroup is delegated a cgroup of its own, by which the daemon finds its processes; the daemon looks every two
seconds from outside the run):

- **each run's ledger row**, `self.run`: what it ran (gate, merge gate, tests, planted revert, count, install build,
  or a session's command), in which tree and branch, under which budget (the day's spend and line, the branch's), the
  view (`bare`), its exit and seconds, and everything it was seen to reach outside its tree;
- **told to the owner at once**, an FYI through the outbox of the post kind `notice` (issue 100, the owner,
  2026-12-11: "this should be in the notify channel not my DM"): the Discord binding writes it in the announcement
  place, `theseus-notify` (bound by `notify = true`), and in his DM when none is bound, as every FYI goes. It is told
  for a run that changed the daemon's config, the loop's clone (its config, hooks, `info/`, main's and origin's refs,
  replace refs), git's own configuration as the daemon's git reads it (the system's and the user's files and every
  file they or the clone's config include: a signing program, a hook path), main's frozen gate scripts, or a keel
  file (main's guard's hold, read from `origin/main`: its `KEEL_FILES`, every file under the directories it holds
  whole, and the tree's `scripts/gate.sh`) in a tree that is not one of the loop's own item trees (a merge's, a
  planted revert's or an install's phase tree, the unmodified base's tree), or whose process reached the daemon's
  socket and read as the owner. **One unique message an hour** (the owner: "dedupe, don't squash unique
  messages"): a message is the run's tree and what was seen, never its command line, and the same message is sent
  at most once an hour; several live runs in one tree that see one change make one message, and a different file or
  tree is always sent. The map is the watch's, shared by every live run, bounded (1,024 messages, the oldest
  forgotten first, which can only send a message again), and a restart forgets it. Every reach is still in its
  run's row and the digest;
- **recorded only**: the daemon's socket reached as a job, a signing program (`gpg`, `ssh-keygen`, `op`, ...) or a
  network program (`curl`, `ssh`, `gh`, ...) running, a TCP connection off the machine, and a keel file changed in
  the loop's own item tree (a worktree right under `<state>/self/trees` that the loop did not mark as a phase tree):
  its builder edits keel files there in the ordinary course while its long commands run, and the keel guard and the
  owner's signed acknowledgement hold them at the join (issue 100);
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

**Putting the mask back** is one revert: `git revert` the commit "self: builds, tests and gates run bare (issue 99
line 1)". It brings back the light mask over the loop's runs and its self-build parts (`Sandbox::self_build_mask`,
`self_command_mask`, `keep_links`, `MaskSpec::read_only` and `overlay`, the cgroups shown read-only to a run) with
their tests, and the nine sudo tests go red in the loop's own gate again. The watch stays, as a record of the runs
under the mask. No setting is involved, by the owner's wish.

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

A week with builds says where they ran (on the machine, bare, no L1), how many tests its gates found red on main the
same way, and how many base-red items closed (`rsi/digest/outcomes.rs`), and then the loop's own runs and what they
reached (`rsi/digest/runs.rs`).
