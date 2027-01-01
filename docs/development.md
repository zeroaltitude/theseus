# How Theseus is developed

Theseus is built by AI agents in small, reviewed steps. The rules on this page apply to whoever does the work: an agent
session on the owner's machine, a cloud coding session, or, since v1, Theseus itself. They cover where work happens,
what proves it, how it reaches `main`, how it is installed and released, how it is measured, and what Theseus may
change about itself without asking.

Six other documents go deeper, and this page links to them rather than repeating them:

- [`working-agreement.md`](working-agreement.md): the rules the agents work by, stated as rules: GitHub issues as the
  sole record, releases, lanes, the two machines, review under the impact rule, the owner's keel acknowledgement,
  land trains, installs on the owner's go, budgets, packs and benchmarks, signing and the public-repository rules.
  Where this page and that one disagree, that one is newer;
- the root [`AGENTS.md`](../AGENTS.md): the principles that bind code, the crate map, and the generated files;
- [`scripts/AGENTS.md`](../scripts/AGENTS.md): the scripts, and the gate's phases in order;
- [`scripts/RELEASES.md`](../scripts/RELEASES.md): the pinned toolchain, the build script and the release profiles,
  the reproducibility check, the installed service, the smokes, and the build host — moved out of
  `scripts/AGENTS.md` on 2026-11-10, verbatim, to get that file back under the context loader's
  64 KiB ceiling;
- [`scripts/GATE.md`](../scripts/GATE.md): running the gate on a busy machine — the disk floor, the shared lock,
  the bench busy allowance, and how long it takes — moved out of the same file on the same day, the same way;
- [`design/rsi-plan.md`](design/rsi-plan.md): the self-improvement design.

## Contents

1. [The shape of the work](#the-shape-of-the-work)
2. [Where work happens](#where-work-happens)
3. [Proof: what every change carries](#proof-what-every-change-carries)
4. [The gate](#the-gate)
5. [The keel](#the-keel)
6. [Shape: files and functions](#shape-files-and-functions)
7. [Review](#review)
8. [Joins](#joins)
9. [Installing](#installing)
10. [Version cuts and releases](#version-cuts-and-releases)
11. [Budgets the code is held to](#budgets-the-code-is-held-to)
12. [The store's format](#the-stores-format)
13. [Configuration changes](#configuration-changes)
14. [Self-improvement](#self-improvement)
15. [Branch hygiene](#branch-hygiene)
16. [Benchmarks](#benchmarks)
17. [The docs that move with the code](#the-docs-that-move-with-the-code)
18. [Commits](#commits)
19. [Models and roles](#models-and-roles)

## The shape of the work

```text
 issue ──► branch ──► gate ──► review ──► join ──► main's gate ──► push ──► install ──► docs
            │          (no      │          (plain    (with the       (never
            │          benches) │          merge)    benches)        forced)
   lane, cloud row,        written review, planted
   or self branch          revert, live check
```

- **One spine.** `main` moves one join at a time, and only through a join whose gate ran on the merge itself.
- **Many branches beside it.** Independent work runs in parallel. Each piece has its own branch, worktree and build
  directory, and reaches `main` only at a join.
- **Every step is proven, reviewed and recorded.** Each step has a failing test first, a planted revert, a live check
  on a scratch daemon, and, where the model in charge decides on one, a written review by a different session on a different model. Its record is its GitHub
  issue, with a design note under [`design/`](design/README.md) where it is more than a small fix.
- **The owner decides the keel and the install; everything else acts, then tells.** Some changes need the owner's
  signed yes: deleting or loosening a test, budget or ceiling; a one-way store change; a security, policy or spend
  change. Everything else is built, gated and landed, and the owner is told afterwards what changed. An agent's land
  is installed only on the owner's go ([working-agreement.md](working-agreement.md#8-land-trains-builds-and-installs));
  Theseus's own loop installs its joins where `[self] install` lets it.

## Where work happens

### The spine

The spine is the checkout of `main`. Joins happen there, the gate runs there with its benches, and installs are built
from it. Nobody develops in it.

### Lanes

A lane is local work beside the spine:

- **Its own worktree**, on branch `fix/<slug>`, `feat/<slug>` or `docs/<slug>`, from a fresh `origin/main`.
- **Its own build directory**: the worktree's own `target/`, or a `CARGO_TARGET_DIR` of its own with a `target`
  symlink to it, because the gate runs `target/debug/theseus-sim` by a relative path. Never use the spine's `target/`:
  a shared target directory poisons both trees' builds. Delete the directory when the lane ends.
- **Its own crate or directory.** Shared files change only at the join:
  - `scripts/gate.sh` and `deny.toml`;
  - the cockpit's routes and `cockpit/src/protocol.ts`;
  - the CLI's `main.rs`;
  - any dispatch `match`.

  The one exception is the line that adds a lane's crate to the workspace's `members`.
- **A gate without the timing benches**, `THESEUS_GATE_NO_BENCH=1 scripts/gate.sh`, run on the worker machine
  ([working-agreement.md](working-agreement.md#4-the-two-machines)); on a shared host, niced, with
  `CARGO_BUILD_JOBS=4` and `NEXTEST_TEST_THREADS=4`. A lane that touches the start path also runs the lifecycle bench
  once before its land: alone, at normal priority, with the result quoted.

**The main working tree stays on `main`.** Work on, test or review another commit in a worktree of your own; read
one with `git show <commit>:<path>`. `scripts/main-tree-guard.sh install` (run by `scripts/setup.sh`) installs a hook
that puts the main tree straight back on `main` when a checkout moves it, and fails that checkout (issue 15). No hook
fires for `git reset` or `git merge`, so the guard does not cover them: in the main tree they are for the join's
fast-forward and reset of `main` and the install's fast-forward, never for looking at another commit. A bisect there
is left to finish. Not covered either: `git checkout -B main <commit>`, which moves `main` itself, and a rebase: one of
`main` ends on `main`, but `git rebase <upstream> <other branch>` can end on that branch, and with git's default
backend nothing the hook says during a rebase is shown.

A lane pushes only its own branch. The machine has room for only a few compiling trees at once. Each tree is many
gigabytes, and the whole machine slows past three concurrent compiles. So a build starts only when a capacity check
says there is room, and idle lanes are closed rather than kept.

### Cloud rows

A cloud row is one piece of work done by a cloud coding session on its own branch, `cloud/<date>-<slug>`, cut from a
named commit of `main`.

- **The task is the branch's first commit**, `CLOUD_TASK.md`. It holds:
  - the task and the files in play;
  - the acceptance tests and the planted reverts to make;
  - where `main` is: its commit, store format, and the long-file ceilings at that commit;
  - the sibling rows of the same batch, and which files each one owns;
  - the shared rules every row follows: tests first, nothing lost, no new always-loaded tool text, no store format
    change, no new dependency, no person's name, and never loosening a test, budget, cap or ceiling.
  - **both halves of the keel, named as two things** ([The keel](#the-keel)): (a) the guarded FILE list, about
    *where* the row edits, and (b) the erosion rules, about *what its edit does, in any file anywhere in the tree*.
    A brief that clears (a) has said nothing about (b), and a row told "that file is not keel-class, so no `Keel:`
    trailer is needed" has been told something false. A brief's ruling that deletes or weakens an assertion carries
    the owner's quote, or is marked in the brief as still needing one; a row may never invent it.
- **The report is its last commit**, `CLOUD_REPORT.md`, with the subject `cloud report (not for main)`. It says what
  the row built, the commands that proved it, its planted reverts, the keel guard's output, what it could not run, and
  what it left open. The review reads the report but trusts the diff and its own runs, never the session's own words.
- **A cloud gate skips the timing benches.** The cloud machine is small and shared, so the join's gate runs the
  benches. A row that changes what the lifecycle bench drives (the daemon's start and stop, the turn path, the Discord
  binding) has the bench run on the merge before its join gate.
- **Rows come in batches**: several independent rows cut from one commit, each in its own area, so their joins
  conflict as little as possible. A row that depends on another is staged until that one joins.

Cloud commits are unsigned. The join's merge commit is signed.

### Self branches

Since v1, Theseus builds branches for its own backlog, named `self/<date>-<slug>`. Each lives in a dedicated clone, in
a worktree with its own build directory under the daemon's state directory. Since issue 96 its gate runs on the
machine, as the daemon's user, and since issue 99 bare (no mask: root's files are root's, and main's sudo tests pass
there), watched rather than guarded. See [Self-improvement](#self-improvement).

## Proof: what every change carries

Each of these rules was learned the hard way; the items are in the spec's Part III.

- **A failing test first.** A fix starts from a test that fails the way the bug did.
- **Goldens before a move.** A refactor starts with goldens of today's behaviour and ends byte-identical. A change that
  must alter a golden rewrites it with `THESEUS_GOLDEN=write`, and the review checks that only the intended lines moved.
- **A planted revert.** Switch the fix off and see the new test fail as the bug did, then put the fix back.
  - Restore the file with a fresh mtime (`touch` it). Otherwise cargo keeps the reverted build, and the "fixed" run
    proves nothing.
  - A branch whose tests pass with its fix undone is unproved, and is rejected.
  - A planted revert that no test catches is a finding: add the test, then plant again.
- **A live check on a scratch daemon** for every change in behaviour.
  - Run the step's own build, with its own `--config`, `--socket` and `--state-dir`.
  - Use a fresh state directory or a copy of a store, never the operator's own daemon.
  - Turn `[discord]` and `[web]` off unless the check needs them, and check that a port is free right before binding
    it.
- **A race is reproduced under load before it is fixed.** Priority makes the load, not the number of processes: run
  the load at a *higher* priority than the test (the test niced, the load not). Prove "waits for nothing" on tokio's
  paused clock rather than by timing it.
- **A flaky negative assertion is a finding.** If "nothing of X reached Y" fails once, the leak happens, sometimes.
  Such a test never goes on the flaky list.
- **Hermetic tests.** A fixture never inherits the operator's global config, git's included. Git calls in fixtures
  turn automatic maintenance off. A job a test core runs finds a stand-in `theseus` first on its `PATH`
  (`test_support::stub_cli`), which writes down its arguments and does nothing else: a test that shells the CLI by
  name never runs the installed one. A suite run outside `scripts/routine-test.sh` once switched the operator's live
  profile that way (2026-12-02).
- **Invented names** in fixtures, tests and commits: the repository is public.

### Routine Rust tests

From the checkout, run `scripts/routine-test.sh` for the workspace or pass nextest run arguments
(for example, `scripts/routine-test.sh -p theseus-core --lib -E 'test(/^rsi::join::/)'`). Use it for every
targeted run, never a bare `cargo nextest run` or `cargo test`: a bare run keeps your own `HOME` and `PATH`, and what
it starts can reach your own running daemon.
The gate runs its Rust tests through this same command. Each invocation uses a temporary home and XDG
directories, with no operator socket, state directory, config, vault token or D-Bus address. Cargo and
rustup keep their existing toolchains and caches. Test-process temporary files live under a private
directory in `/tmp`, not the caller's possibly repository-local `TMPDIR`. This is not a sandbox: fixtures must still supply
their own service layout and installer; no routine test may consult or change the installed service.
Run the opt-in real-systemd integration check directly on a disposable host, never by enabling it in
the routine suite. The wrapper changes no nextest filters, timeouts or retries.

## The gate

`scripts/gate.sh` runs before every commit, in the tree being committed. Chain the commit to it with `&&`: a `;` once
let an unformatted commit through.

```bash
THESEUS_GATE_NO_BENCH=1 scripts/gate.sh && git commit -S -F msg.txt     # a branch
scripts/gate.sh && git commit -S -F msg.txt                             # a join, on main: with the benches
```

The phases run in this order, and the first failure stops the gate:

| Phase | Lock | What it holds |
|---|---|---|
| `door` | no | When this tree's `gate.sh` differs from `main`'s, `main`'s copy judges the tree first |
| `keel`, `keel tests` | no | No test, budget, cap or ceiling deleted or loosened without the owner's signed ack ([The keel](#the-keel)) |
| `fmt` | no | `cargo fmt --all -- --check` |
| `shape` | no | No Rust file over 2,500 lines unless listed with a ceiling |
| `status page` | no | `docs/status.md`'s version line names the workspace version and the newest release tag, and each tag's tree holds its own version (`scripts/status-page.py`) |
| `features` | no | The shipped binaries, built alone, get the same features as in the workspace |
| `clippy` | no | `-D warnings` over the workspace, which also holds the function budget |
| cockpit | no | `npm run lint`, `npm test`, `npm run build` |
| `test build` | no | Builds everything the suite and the benches run, once |
| reader rule | **yes** | Nothing is declared without its reader |
| suite | **yes** | `scripts/routine-test.sh --workspace --no-fail-fast` |
| protocol types | **yes** | the generator test rewrites `cockpit/src/protocol.gen/`, and it must match the commit |
| lifecycle bench | **yes** | The start, shutdown, crash-restart and binary-swap budgets (skipped on a branch) |
| jobs bench | **yes** | An L1 job's start p95 (skipped on a branch) |
| turn bench | **yes** | A plain turn's frames, counted |
| first request | **yes** | Each kind of place's first request, in tokens, against its budget |
| size | no | The release binary's growth, when a release build of this commit exists |
| `deny` | no | Licences, advisories, bans and sources, offline |

- **The lock.** The tests and benches need the machine to themselves, so the gate takes one machine-wide lock, and only
  around the locked phases; it compiles outside the lock. Never wrap the gate in `flock`: it would wait for itself, and
  it refuses to start when a parent process holds the lock.
- **The busy allowance.** Before the benches, the gate waits up to two minutes for a quiet machine. If it finds none,
  the timing budgets (never the counts) get a calibrated overage. A miss reruns once, and only a second miss fails.
  - Runs carried by the allowance are marked in the bench history.
  - A string of them means either a regression that the busy machine hid, or a machine that stays busy. Read them
    before raising the allowance.
- **The flaky list.** A test may be listed for two retries if it fails under load by construction and an issue exists
  to fix it.
  - One test at a time, never a blanket retry.
  - No retry is hidden: the gate prints and logs every test that passed only on a retry.
  - A flaky test that is not on the list fails the gate.
- **The flake hunt: no test may fail by chance.** `scripts/flake-hunt.sh N [--load] [--threads T] [--view]` runs the
  gate's own suite command N whole times and counts, per test, the runs it failed in. Run it on a build host, never on
  the owner's machine: a run is minutes of every core. Before a release, ten of each:
  `scripts/flake-hunt.sh 10 --load` (twice the cores in CPU burners beside the suite),
  `scripts/flake-hunt.sh 10 --threads 96` (the suite crowding itself) and
  `scripts/flake-hunt.sh 10 --view` (inside the sandbox the self loop's join runs the gate in).
  - Every failed test is printed with its own output and kept under `target/flake-hunt/`, with a table at the end. A
    test that fails once in ten runs is a finding: fix its cause (a real clock, a shared port or path, an order
    dependence); never add a retry for it.
  - `--filter EXPR` narrows the hunt to the tests of a nextest filterset, to run one test two hundred times.
  - A test that measures real elapsed time against a short limit runs on tokio's paused clock when its timer is the
    code's own (`#[tokio::test(start_paused = true)]` and `tokio::time::Instant`), or is given a limit load cannot
    reach, or says why it is sound as it is.
  - **A speed promise in a test** is a bound on how fast the product answers (a stop within a second, a change reaching
    an adapter within 10 ms), as opposed to a mechanism (an order, a count, a timer the code owns) or a fixture's
    patience (how long a test waits for something to happen at all). Write a promise with
    `theseus_tools::Busy` (and `theseus_sim::Busy`): `let busy = Busy::before();` just before the timed
    region, then `busy.keeps(elapsed, bound)` for each bound, and put `{busy}` in the message. On a quiet machine the
    factor reads 1 and the bound is exactly the promise; on a machine that gives each thread a fraction of a core it is
    held in proportion to how slowly a thread got its turn, before the region and when the bound is passed, never more
    than `BOUND_CAP` (10) times, so a product that is really slower still fails. `Busy::when_late()` reads the machine
    only when a bound is passed (a long region, or many). A limit that is an input (a fake's latency and the margin
    under it) grows with its bound by `theseus_tools::bound_factor()`.
  - What scaling cannot fix, and a test must not: a bound set just under a constant of the product (a backstop, a
    grace, an answer window), because a scaled bound could then no longer tell the behaviour from a slow machine.
    Those tests say so in their docs; the product's constants are never scaled.
  - **What a fixed limit cannot fix: measure the thing the promise names, on the clock that owns it.** A wall clock
    from a request to a process's exit holds the harness's own polling, the client's connect and the process's
    teardown, which a crowd starves as much as the product (the outbox's grace test read 1 s to 3.5 s beside 64 busy
    loops while the daemon's own log put its whole stop at 74 ms and its wait for the post at 51 ms). When the product
    times the step itself (a `waited_ms` on a log line, a `stop phase` line), the test reads that; the `Busy` limit is
    then over the quantity the test's name promises.
  - **Wait for the event, not for a quiet window or a fixed length of run.** A background writer the test is not about
    (the memory pass's `memory.labeled` rows, ten of them, a second or more after the turns) outlasts any window of
    quiet: switch it off in that rig, or filter its rows out as the cancel-frames test does. A job that prints for four
    seconds and is read at seven is a test of the sampler's luck; let the job print until the test has what it needs
    and says enough. A notification that follows another (`work.notice` after the `work.changed` that ends a question)
    is waited for, never read at the moment the first arrives.
  - **A race between a notice and a step is ordered by hand, not raced.** The stop's notice to the turns of its
    execution (`StopNotice`) and the kernel's own stop can come in either order; the test lands the notice between the
    turn's hold and its admission with `admit_hook`, and calls the stop's second half (`Core::stop_after_landing`)
    after the turn has ended, so the order is the test's and no clock is read.
  - **A test never picks a port and then hands it to a daemon.** Binding `127.0.0.1:0`, dropping the listener and
    passing the number is a promise the kernel does not keep: the port is free for whoever asks next, another test's
    daemon among them, and the test then talks to that one, which serves the same pages and goes away with its own
    test (an empty status line, `its own page at localhost: `, 1 gate in many). Configure `port = 0` and read the port
    from the daemon's log (`Served::web_port`). To see the fault, narrow the ephemeral range in a namespace of your
    own (`unshare -Urn`, then `/proc/sys/net/ipv4/ip_local_port_range` to `40000 43999`) and hammer the old and the new
    code: 65 of 1000 against 0 of 1000.
  - **A hammer finds a 3 % race in minutes.** Whole hunts of one test (`--filter`, one run after another) found the
    stop test 4 times in 150; the test's own binary run 600 times, 16 at a time, beside the burners (`cargo test
    --no-run --message-format=json` names the binary; `xargs -P 16`; each run's output kept) found it 17 times in
    600 in five minutes, and showed the same cause in each failing log, where a debug print planted on the box
    (never committed) named the two stops. Confirm a fix with the same hammer: 0 of 600.

- **A gate at 0 % CPU is waiting on a lock**: this one, or cargo's package cache. The gate's log names the holder;
  find it before waiting longer.
- **The gate's own cost has a history**: a per-phase timing table, printed at the end and appended to a CSV. Read it
  before calling a gate slow.
- **Give the gate time.** Waiting for the lock and for a quiet machine can each add minutes, and a cold tree's first
  gate compiles everything. Give its command a timeout of at least 30 minutes.

## The keel

The keel is what no agent, Theseus included, may erode on its own. `scripts/keel-guard.py`, the gate's first phase,
judges the net change of the range against `main`: by its place (a guarded file) and by its numbers (a guarded limit).
It reports each as `path:line: rule: old -> new`:

| Rule | What it catches |
|---|---|
| `allow-added` | A lint level lowered in a `Cargo.toml`, or a looser clippy threshold |
| `budget-raised` | A lifecycle, turn, jobs or first-request budget, or the busy allowance's default |
| `cap-raised` | A spend or loop cap: the benchmarks', the config template's, or a cap's default in code |
| `ceiling-raised` | A long-file ceiling, the shape limit, or nextest's retries and timeouts |
| `ci-loosened` | A CI step removed or changed, or made to continue on error |
| `keel-file` | The guard itself, its test suite, the gate's door, or a gate phase removed |
| `locked-flow` | The owner-locked Discord DM task flow changed: a golden under `crates/theseus-discord/src/golden/` edited or removed. The trailer quotes his OK for that change |
| `owner-reach` | A change inside a function that decides who may act as the owner, or from where (the place rule's owner checks and which places count as private, `judge_act`, which surfaces and tools are the owner's alone and the free AWS reads an agent may answer, a channel's privacy, a guild's trust), or one of them gone from its file. It reads inside those items only: a function they call, or a new caller that goes around them, is review's to catch |

**A changed test is named, and the reviewer answers for it** (issue 174; the owner, 2026-12-24: "whether a test got
weaker goes to the reviewer, who must say so"). Whether a test was weakened is a question about what it means, so the
guard no longer reads assertions for it. It prints every test the range removes, moves or changes, the test code that
changed beside them, and the fixtures, goldens and scripts they read, as `keel: test: path:line: test-changed: name`, and fails nothing for it. No `Keel:` line
is written for a test any more; one in an older commit is passed over.

- **On the self loop's branches** the join gives that list to the independent reviewer, whose form has an answer for each
  by name. An accept that leaves one out, or that says one is not right, is a reject. The answers stand on the publish
  card and in the pull request. With no review the model that hands the change in answers for each before its gate, and the
  card says that the answers are its own.
- **On every other branch** its reviewer (with no review, its author) is given the list (`python3 scripts/keel-guard.py --base origin/main`) and says
  of each, by name, whether what it held is still held; the answers go in the branch's report. Nothing in the gate can
  tell that a review said it: a branch lands without it only if whoever lands it did not look.

**Two halves, and a brief must say which it means.** `keel-file` and `locked-flow` are about WHERE you edit: `KEEL_FILES`,
`KEEL_PREFIXES` and `LOCKED_FLOW_PREFIXES` in `scripts/keel-guard.py` name files whose edit needs an ack whatever the edit does. The
other rules are about a guarded number or item in a named file, so "the file is not in `KEEL_FILES`" does not mean that no
`Keel:` trailer is needed.

- **The ack.** A finding passes only when a commit in the range carries a trailer
  `Keel: <rule> <path>[, <path>…] — <why>`, signed by a signer's key in
  `scripts/keel-signers`. That list says who may sign for this project; who owns the machine a Theseus runs on is
  another question ([design/taking-in.md](design/taking-in.md)). Here the one signer is the owner.
  - The list is read as it is at the base, so a branch cannot list its own key.
  - An unsigned trailer, or one signed by a key the list does not name, counts for nothing. An ssh signature is
    checked against the list's own ssh keys, never the machine's allowed-signers file.
  - `python3 scripts/keel-guard.py --base <main> --head HEAD --quiet` prints the exact lines to fill in.
- **The owner's key.** The list's `routine` line, the key the agents who build this repository sign with, acked a removed
  test until issue 174, and acks nothing now. A Theseus that signs its merges with it carries the maintainer's press.
  - **`signer`** (`owner` until issue 180, which still reads) acks every rule. His key is an ssh key held by 1Password on his own desktop, which asks him to approve
    each signature, in a vault the agents cannot read (named in the list on his word, 2026-11-14). He gives the
    signature from chat: he says yes in his DM, the agent runs `scripts/keel-ack.sh`, and his approval signs. So every
    ack needs that prompt on his screen; a prompt he did not expect is the alarm.
  - **Signing from WSL.** Linux `ssh-keygen` inside WSL does not reach 1Password; `scripts/keel-ssh-sign.sh`, which
    `keel-ack.sh` passes as git's ssh program for that one commit, hands the signature to Windows' own ssh-keygen.
    The machine needs 1Password's ssh agent on, Windows' "OpenSSH Authentication Agent" service stopped, and Windows
    OpenSSH at `C:\Windows\System32\OpenSSH`. Elsewhere it is plain `ssh-keygen` and the operator's own agent.
  - **`signer none`** in the list means no such key: nothing can sign the class. The guard keeps that reading, and
    refuses `signer none` beside a signer's key.
- **What the key enforces, and what it does not.** No agent's key acks anything, Theseus's own included. A change that
  touches a keel **path class** is named on the owner's publish card too (`crates/theseus-core/src/rsi/join/keel.rs`).
  No rule is exempt from the ack; every rule is the owner's to sign. Since issue 111 a self join's merge has one more
  form of it: the owner's own press in his DM on the publish card that named the finding, which the join's gate reads
  as `THESEUS_KEEL_PRESSED` (that merge only, files exactly as the pressed head had them;
  [design/self-one-press.md](design/self-one-press.md)). Since build 307 that press takes a fresh code from his authenticator
  app, and a builder's branch can be handed in for the same card ([design/handed-in.md](design/handed-in.md)). Every other branch
  needs the signed ack, and so does every change to a file of the guard's `SIGNATURE_ALONE`.
- **Who writes a `Keel:` trailer.** The owner's key signs it: written only after he has said yes to that specific change,
  quoting the yes in the trailer's reason (`scripts/keel-ack.sh`).
  - Any edit to the guard is still `keel-file`, even one that tightens it.
  - Without a yes, avoid the finding.
- **What "his yes" has to be before an agent may prepare a trailer of his class: all five, or none.** The bullet
  above states the rule; this is the test that applies it when the hand on the keyboard is an agent. An agent may
  prepare such an ack only when every one of these holds, and one failure means stop and report rather than ack:
  1. **A specific, dated, quotable owner utterance already in the record** — not an inference, not a stated
     default, not a prior agent's recommendation, not an assent to a bundle that happened to contain it.
  2. **It covers exactly the bytes that move.** Nothing is acked by generalising from it.
  3. **The file moves *because* of the change he asked for, and the tree reds if it does not move.** The ack is
     forced by his ruling, not chosen; an ack that the change could have avoided is one that should have been.
  4. **The trailer quotes the utterance verbatim, with a dereferenceable id, and names every moving path.**
  5. **The ack is declared, never silent.** The agent's report says that it acked, which finding, why, and hands
     the ratification up. A silent ack is a violation even when the other four hold.
- **The hard negative, whatever the agent believes the owner said.** An agent never acks `keel-file`, `cap-raised`,
  `ceiling-raised`, `ci-loosened` or `owner-reach`, and never adds a key to `scripts/keel-signers`:
  those change what the guard itself can see, or what Theseus may reach, and only the owner's own hand moves them,
  unless he says in words that an agent may do that one thing, and the commit quotes it (2026-11-14: "an agent may
  sign this one", for the two-keys change's acknowledgement; "Yes that sounds good", for naming his key).
- **The base's guard judges.** The gate runs the base's copy of the guard, never the branch's.
- **The door.** A branch's `gate.sh` could drop the keel phase and then judge itself with its weakened copy. So when a
  tree's `gate.sh` differs from `main`'s, `main`'s copy runs first. A caller that trusts nothing in the tree (a join,
  and Theseus's own self-join) starts `main`'s copy itself:

  ```bash
  blob=$(git rev-parse origin/main:scripts/gate.sh) && git cat-file blob "$blob" >"/tmp/gate-$blob.sh" &&
    THESEUS_GATE_ROOT="$PWD" bash "/tmp/gate-$blob.sh"
  ```

The rest of the hard keel is not a gate phase, but it holds the same way. Each of these needs the owner's yes:

- a one-way store format bump;
- security, policy, secret, permission and IAM changes;
- spend limits;
- resuming self-improvement after its kill switch.

## Shape: files and functions

- **Functions.** clippy's `too_many_lines` (over 100 lines) and `cognitive_complexity` (over 25) are on for the whole
  workspace.
  - Older offenders carry `#[expect(..., reason = "...")]`, so the list can only shrink. A function that drops under
    the limit leaves its `expect` unfulfilled, and that fails the gate until the attribute goes.
  - A new function over the limit is split; it never gets a new `expect`.
  - `scripts/shape-expect.py` regenerates the marks after a threshold change, or after a conflict in them. Never
    resolve those attributes by hand.
- **Files.** No Rust file may exceed 2,500 lines unless `scripts/long-files.txt` lists it with a ceiling and a reason.
  - A listed file past its ceiling fails.
  - A listed file back under 2,500 lines fails until its entry is removed.
  - Raising a ceiling is a keel finding.
- **Ceilings collide at a join.** Two branches can each fit under a file's ceiling and still exceed it once merged.
  Check the merged lengths before the gate. The fix is a split, not a raised ceiling. Near a ceiling, add new code in a
  new module and only a `mod` line to the long file.

## Review

Whether a branch is reviewed before it joins is a decision of the model in charge, made for each and said with its reason;
with nothing said, it is. What to weigh is in
[working-agreement.md](working-agreement.md#6-review-and-done-judged-by-impact). A review is by a session other than the
one that built the branch, on a different model.

**The impact rule, and two rounds at most** (the owner, 2026-11-14). A finding is blocking only when it is wrong
behaviour a person would meet, lost data, a safety hole (the sandbox, trust, approvals, the keel, a secret or a name in
public), a broken build or a failing test, or a "Closes" plainly not met. Everything else is a note and causes no
round. Round 2 is the same reviewer checking only the blocking fixes; the reviewer applies mechanical fixes itself
([working-agreement.md](working-agreement.md#6-review-and-done-judged-by-impact)).

A review:

- reads the diff whole, against the task and what it was meant to do;
- reruns the row's own tests, and the touched crates' suites, on the branch merged onto today's `main`;
- reruns the planted reverts and records each as caught or missed (Theseus's self-join does this in code, before any
  reviewer is paid);
- checks the report's claims: a report's "environmental" failure has hidden a real one before;
- reads the keel guard's findings and names the exact trailers needed, or "none";
- checks the semantic conflicts listed under [Joins](#joins);
- checks the docs the step owes (Part III, `status.md`, the nearest `AGENTS.md`) and the public-repo rules (no names,
  no private paths, no secrets);
- writes a verdict first: `ACCEPT`, `ACCEPT WITH A JOIN FIX` (with the fix's text), or `REJECT`. The findings follow,
  and the live check to run after the install.

A finding is fixed before the join, or recorded as an issue.

## Joins

A join takes reviewed work onto `main`. Only one join runs at a time. The agents land reviewed branches together as a
land train: one integration branch, one main gate, one build
([working-agreement.md](working-agreement.md#8-land-trains-builds-and-installs)). Theseus's own loop joins too, so
fetch `origin/main` again before the push and merge in whatever it landed.

1. **Dry run.** `git merge-tree --write-tree origin/main <branch>` (git 2.38 or newer) shows the conflicts without
   touching a tree. Chain later merges onto the result with `git commit-tree` to dry-run a whole batch.
2. **Merge, plainly**, in a review tree: `git merge --no-ff <branch>`.
   - **Never rebase, cherry-pick, or re-sign the branch's commits.** A rebase rewrites the reviewed commits, so what
     joins would not be what was reviewed and gated, and the branch would no longer show as merged.
   - Resolve conflicts in the merge commit. Remove the cloud row's `CLOUD_TASK.md` and `CLOUD_REPORT.md` there too.
   - Anything more the join needs, such as a semantic fix the merge did not show, is a separate signed commit after it:
     `join fix: <what>`.
3. **Regenerate, never hand-merge**: `Cargo.lock`, the generated TypeScript, and the shape marks.
4. **Check what a clean merge can still break.** A textually clean merge has more than once quietly undone another
   branch's change. Warm the build first (build, test build, clippy), run each row's own tests on the merged tree, and
   read the merged diff for:
   - a struct one side gave a field and the other built literally (add the field, or `..Default::default()`);
   - an enum one side gave a variant, and a `match` on it the other side wrote (choose the arm on purpose, and test
     it);
   - two sides adding a method of the same name;
   - counts both sides bumped: array lengths, registries, pack counts;
   - caps, limits and budgets that one side set and the other side's older copy dropped (the keel guard is the
     backstop for this, not the method);
   - two branches each under a long-file ceiling and together over it, or two functions that each grew a little and
     together crossed 100 lines;
   - a store format number both sides claimed;
   - a test one side moved and the other changed.
5. **Land and gate.** Take the join lock, fast-forward `main` to the reviewed merge chain, and run `main`'s gate on it
   through the door, with the benches.
   - Every route that lands on `main` recounts `STATS.md` (the landing tool, the self loop's join); the gate refuses a
     tree on `main` whose `STATS.md` line counts are stale (`scripts/stats.py --check`).
   - A red gate is never rerun until it happens to pass.
   - If the red is in the branch, reset `main` (it was never pushed), fix the branch, and take the lock again.
   - If the red is a race in a test no branch touched, fix the race in its own commit, then land and gate the two
     together.
   - **A landing's verdict comes from a run of the full set, on the exact tree that lands.** A gate that ran under a
     default-filter, or with tests withheld, is evidence for a branch and never the verdict for a landing: a test the
     filter left out can be red on `main` while that gate says `ok`, and one did, for hours. The gate says which set
     it ran: `gate: suite set: FULL, …` or `gate: suite set: PARTIAL, run under …`, under its table and again in the
     suite's own output. Where a landing races two hosts, it waits for the host that runs the full set and never
     takes whichever returns first. `acceptance_journey`'s main test is in the default set of this repository.
6. **Push before you release.** Push `main` (never forced) and confirm `origin/main` is the gated commit. Only then
   release the lock. Releasing first lets the next join's merge reach `origin` ungated. If `main` moved before the
   push, redo the dry run, the merge and the gate.
7. **Clean up.** Delete each joined branch, remote and local, together with its worktree and build directory, when
   you created them ([Branch hygiene](#branch-hygiene)).
8. **Record.** Tick the issue's lines and build the release. The install waits for the owner's go
   ([Installing](#installing)).

## Installing

The owner runs Theseus as a systemd user service. A landed build is installed only on the owner's go: one install per
land train, run by the coordinating agent, agreed with the Theseus agent, and never while a turn runs. The standing yes
for installs that this section once recorded is withdrawn.

1. **Build** the joined commit, from a clean `main` equal to `origin/main`:
   - Run `scripts/build.sh --profile release`. It builds the cockpit first (`npm ci`, then `npm run build`, in
     `cockpit/`), because theseusd embeds it only when it is there and the build is not committed, and it stops, saying
     why, when node or npm is missing, a step fails, or `crates/theseusd/cockpit/dist/index.html` is not there. Then it
     builds with `--locked`, fixed embedded paths, and
     `SOURCE_DATE_EPOCH` from the commit, so two builds of one commit are the same bytes (`scripts/repro.sh` proves
     it).
   - It also checks size: a binary that grew more than 1 MB fails, unless the owner accepted the growth
     (`THESEUS_SIZE_ACCEPT_GROWTH=1`, with the reason recorded).
2. **Back up** the store, the bindings, the unit, the config and the installed binaries. A newer build may move the
   store's format forward, and an older build refuses a newer store: a rollback is a restore.
3. **Copy, then rename**, each installed binary (`build.sh --installed` prints them; `theseus-sim` stays in `target/`).
   Where the unit's `ExecStart` names a root-owned program directory (`/usr/local/lib/theseus/<commit>/`), the copy
   goes through the root-install helper instead, as [setup.md](setup.md#a-root-owned-install) shows; elsewhere:

   ```bash
   for b in $(scripts/build.sh --installed); do
     cp "target/release/$b" "$HOME/.local/bin/.$b.new" && mv -f "$HOME/.local/bin/.$b.new" "$HOME/.local/bin/$b"
   done
   ```

4. **Check the config with the new binary** before the restart: `theseusd --config <file> check` must exit 0. The
   loader rejects unknown keys, so a renamed key fails loudly here instead of being ignored. Fix the operator's file
   in the same step, then check again.
5. **Restart** when no L1 job is running (`scripts/user-service.sh restart`). A running daemon survives the swap, but
   it runs the old build until restarted. The index tender keeps its old image until it restarts too.
6. **Verify**:
   - `theseus health`: secrets ready, the bindings live, the cgroup delegated, the index caught up, and the
     self-improvement line as expected;
   - the journal since the restart has no errors or panics;
   - the installed binaries match the build (`cmp`);
   - `theseus ledger verify` exits 0;
   - `theseus census --place <cli|task|dm> --exact` is within the token budgets;
   - one smoke turn answers;
   - the step's own live check passes against the installed daemon.

`scripts/setup.sh` does all of this on a new machine, from a checkout to a running service ([setup.md](setup.md)).

**Why `release`, and why glibc.** The install is fat LTO with one codegen unit: the smallest binary, which also stays
the least resident, and 8 to 10 % quicker at CPU-bound work. The cost is one slow link per install; a quick build for a
bench or a try-out keeps `release-thin` ([below](#version-cuts-and-releases)). The install is the host's glibc
build, not static musl: the gate, the review's live check and the benches all run glibc builds, so what is installed
is what was tested. The measurements behind both choices are in `scripts/RELEASES.md` ("Releases": the profile pair
under `build.sh`, and "glibc or static musl").

## Version cuts and releases

- **A version cut** freezes features at a named commit and runs the benchmarks on exactly that commit. It then builds
  the `release` profile (fat LTO, one codegen unit) of that commit, tags it, keeps the binaries as a versioned
  artefact, and installs them.
- **Installs and tagged releases are always `release`; `release-thin` is the quick build** (benches, the AWS hand, a
  try-out), never an install.
- **Names.** The first release is **v1**. The fix releases after it are **v1 patch1**, **v1 patch2**, and so on.
- **The freeze holds for what is measured.** The benchmarks build the freeze commit, and a version's benchmark reports
  name it. Fixes may join between the freeze and the cut; the tag names the cut commit, and its message names both.
- **Tags** are signed and annotated, and name the version: `release-1.0.0` for v1, then `release-1.0.1` for v1 patch1,
  `release-1.0.2` for v1 patch2. GitHub lists them under Tags. The workspace version moves with them. The versioned
  binaries are kept with the commit and their sha256 checksums.
- **The status page names the release before the tag.** The cut commit's `docs/status.md` line names the workspace
  version and the newest tag as they are when it is written. Before tagging, `python3 scripts/status-page.py --tag
  release-<version>` refuses a tag name that is not the tree's workspace version. After a tag, the `status page` phase
  fails every gate whose page does not name it, and every gate at all if a tag's tree holds another version.
- **Run `scripts/repro.sh`** before a release, after a toolchain bump, and after a dependency gains a build script.
- **The cut's docs**: the spec's version line, `status.md`, the README's numbers from the cut's benchmark reports, and
  the omnibus of benchmarks.

## Budgets the code is held to

| Budget | Value | Held by |
|---|---|---|
| Start to answering | 50 ms | the lifecycle bench, in the join's gate |
| Clean shutdown | 100 ms | the lifecycle bench |
| Crash and restart | 150 ms | the lifecycle bench |
| Binary swap | 200 ms | the lifecycle bench |
| An L1 job's start, p95 | 25 ms | the jobs bench |
| A plain turn | 4 frames | `tests_m3::a_plain_turn_stays_within_its_frame_budget` and the turn bench |
| First request: a CLI or task session | 9,500 tokens | `tests_first_request` and the gate |
| First request: the owner's DM | 15,000 tokens | `tests_first_request` and the gate |
| First request: a shared channel | 9,700 tokens | `tests_first_request` and the gate |
| First request: headless | 10,100 tokens | `tests_first_request` and the gate |
| Binary growth per build | 1 MB | the size check |

Raising any of these is `budget-raised`: keel.

- **FAST is a primary goal.** A missed lifecycle budget fails the gate just as a failed test does.
  - Serve first: nothing before the socket answers waits on the network, a model, an index rebuild, or work that
    grows with history.
  - New startup work lands with its bench row.
- **Tokens.** The first request's size is the census's own number (`theseus census`), as the provider bills it.
  - Tools are deferred by default (their schemas load when used).
  - A tool is always loaded only when the ledger shows it used in about one session in five of that kind of place.
    It is then named in `first_request::ALWAYS_LOADED` with its reason.
- **Prompting is minimal.** Use the levers in this order:
  1. the provider API's own contract;
  2. the tool's shape;
  3. its description;
  4. its result's metadata;
  5. only then one factual prompt sentence, if a benchmark arm earns it.

  Never examples, persuasion, or "you MUST".
- **Money is a gate.** Every call reserves its worst case before it runs, and every loop has its own day cap. A spend
  limit is not a budget: a limit too close to one call's reservation lets nothing run.

## The store's format

The store has one format number, `MANIFEST_FORMAT`. A step that adds a field to a stored record (nested ones
included), or changes the frame or record encoding:

- **bumps the number in the same commit**, with:
  - a reader for the old layout;
  - a sample of the old layout's bytes, as written by its build, as a literal in theseus-core's `tests_layouts`.
- **Gets its number when it lands on `main`**, not on its branch: two branches would otherwise claim the same number.
  A branch says in its report that it adds a field, and the join assigns the number.
- **Changes the goldens that print the format** with it. Check that each changed line differs only by the number.
- **Is one way for any store it opens.** A build refuses a store newer than it knows, and an older store moves forward
  at its first write. So a format bump is part of the hard keel, and a rollback across one is a restore of the
  pre-install backup.

A new record kind needs no bump. An A/B benchmark across a format bump runs each arm on a store written by its own
build.

## Configuration changes

- **The config is the operator's**, and it holds only what differs from the defaults. A new key or default reaches the
  operator with the build, and nothing rewrites their file.
- **Every new key has a safe default**, documented, commented out, in the template
  (`crates/theseus-core/config/theseus.example.toml`). `example_template_uncommented_still_parses` holds the template
  to the loader.
- **Right over compatible.** A renamed key is renamed everywhere, with no alias. The old key fails loudly at load
  ("renamed to …"), and the operator's file is fixed at install. Stored data stays readable, so the store's format
  rule still applies.
- **Secrets are references**, `op://…` in a vault (or `env:`/`file:` where there is none), never values. Nothing prints,
  logs or stores a secret's value.
- **A key that sets a spend limit, a security posture or a policy is the owner's to set.** A build may add such a key
  with its default, but changing its value on the owner's machine needs the owner's yes.

## Self-improvement

Since v1, Theseus improves itself in one loop, run by its own daemon. The model does not change; the harness around it
does. The design is [`design/rsi-plan.md`](design/rsi-plan.md); the rules are summarised here.

**A new version of a judgment pack goes live on landing** (the owner,
2026-11-14 13:56 MST: "ship it as a new version, but put it into action
immediately; only very rarely do we want live a/b tests"). The new version is named in `judge::WIRED` and in
its root's constant (`CLASSIFY_PACK` for `classify.v6`); the old one stays embedded, its judgments
under its own text; there is no trial period and no ladder wait: a judgment decides, or is not asked (issue 176). A family whose rule counts events by the day (labels,
notices, pins) keeps those events per pack id, and a version with no row of its own counts all of the day's, its
predecessor's included: so the new version is also adopted (`judge::ladder::adopt::ADOPTED`), and its live row starts
its count (issue 101: a version landed on a day the one before had been rolled back by its own rule).

### What it does by itself, then tells the owner

- **Every night it files its own backlog.** It reads its ledger: failed calls and turns, provider errors, invalid tool
  input, the owner's routing corrections, wrong labels, turns past their budgets, and spend lines reached. It also
  reads its health and the judge's report.
  - Each problem becomes a backlog item with its evidence, under a stable cause.
  - The backlog is ranked without a model call.
  - A cause the owner dropped is never filed again.
  - A tool's own refusal (an edit whose text is not in the file) is no cause, but a tool whose refusals are many
    and far above its usual share is: one item, with the numbers, while none of its cause is open or newly filed.
- **It writes its own exam items.** Corrections, wrong labels, failed tasks and slow turns become candidate items. A
  keyed split keeps half of them; the other half was meant for the sealed holdout sets, which are gone (issue 124), and
  is dropped unreviewed.
- **It mines its own habits.** Tool-call sequences that recur across sessions and days become tools. Each one is the
  lightest kind that works, in this order:
  1. a flow over existing tools;
  2. a sandboxed MCP extension with no network or secret;
  3. Rust, which goes through a self branch and a join.

  Each mint is checked by replay on held-out instances and by an A/B against the model doing the work by hand. It is
  kept or retired by its use.
- **It builds the top items** as `self/<date>-<slug>` branches.
  - Each has its own worktree and build directory.
  - Its gate is `main`'s, run through the door, on the machine as the daemon's user (issue 96: no L1), bare (issue
    99: no mask either). Branch code holds the owner's authority while it runs (the daemon's socket, its config, the
    signing agent, the network); the owner chose that, and asked that it be watched, not guarded. Each run of the
    loop's own leaves a `self.run` row (what it ran, in which tree, under which budget, what it reached outside its
    tree); a run that changes the config, the loop's clone, main's frozen gate or a keel file outside the loop's own
    item tree, or reaches the daemon's socket as the owner, is an FYI at once, in the announcement place
    (`theseus-notify`) when one is bound, else his DM, each message at most once an hour (issue 100); a keel file
    edited in the item's own tree is recorded only, since the publish card at the join names it; the weekly digest counts
    the runs and what they reached. What still holds is the review by another model, the gate, signed commits, the
    owner's one press on the publish card (which names every protected thing the change touches and is the keel's
    acknowledgement for that head, issue 111), the budget, the kill switch and `[self] install`. Putting the mask back is
    one revert ([`design/self-open-world.md`](design/self-open-world.md)).
  - Its item is an open problem: what is wrong or wanted, the evidence, and how anyone would know it is done, with
    no list of what not to do. The builder and the fixer have the whole tree, its tests and the gate's own scripts
    included; the review, the gate and the keel judge what they change.
  - It pushes nothing to the public repository. An unfinished branch has a copy in a private place, so that it does not live on
    one machine alone. Only the join sends anything to the public one, and only after the owner has read the change and said yes to its card (below). The scrub of every added line and commit message
    still runs, where the push used to and again before the card.
- **It reviews and joins them.** Each branch goes through, in order:
  1. a planted revert, run by code: if no test fails with the fix undone, the branch is rejected. A test that
     fails is the proof. A build that only breaks (a test that names what the fix added) is accepted as proof but marked
     `build-broke` in the verdict's record. For now the review checks such a proof by reading: an experiment (breaking the fix's
     behaviour in a copy and seeing a test fail) would be stronger, but a reviewer's commands run outside the sandbox and
     a reviewer cannot build inside it, so it is told not to build or run the change's code, and to name a new or changed
     test and the assertion that would fail if the fix were wrong, with `checked` on its form (`verdict.give`), or to
     reject. The row's `proof_check` is `reading`; a review that says nothing of how does not count (a reject).
     The experiment is switched on in code (`REVIEWER_CAN_RUN_THE_EXPERIMENT`) when a reviewer can do it in the
     sandbox. Any other end of a run (on either run) stops it and neither proves nor rejects;
     the same stop on the same head three times in a row holds it for the owner, as a review that keeps failing is.
     A branch that changes test files and nothing else has nothing to undo, so no run can prove it: it is marked
     `test-only`, and the review judges it by reading. The reviewer is told to name what was wrong with the test, what
     puts it right and the assertion that still catches a fault in the code, and to reject a test that holds less than
     it did or hides such a fault; an accept that does not say `checked: reading` does not count. One other changed
     file, a document included, and the revert decides as before;
  2. a review on a different model from the builder's, unless the model that handed the change in decided that it needs none
     (`rsi/review_choice.rs`, `rsi/join/unreviewed.rs`; the owner, 2026-12-30). It says so with `review` on
     `self.propose_change`, for this one commit, with a line of why and its own answer for each test the change removes or
     changes. Then only the reviewer's turn is left out: step 1 and all that follows run. The verdict's row says `not-reviewed`,
     never `accept`; the card opens with it, with the reason, with an earlier review it names, and with what nobody has checked
     (a `build-broke` or `test-only` proof, a version before that a review sent back). With nothing said, for a commit a fixer
     added to since, or with a test left out, it is reviewed;
  3. the keel check, which holds nothing: what it finds is named on the card (issue 111);
  4. **the owner's yes.** The join is the one publication the owner is asked about, and since issue 111 the only
     approval in front of a self change. It asks one card for the head it would publish. Its first line says what a
     yes does (under `[self] install = "auto"`: it publishes to main AND installs, with no second card). Then every
     protected thing the change touches, whole and in plain words: each keel class by path, each keel guard finding,
     spend keys, config defaults, a store format bump and each package. Then the item's title, the branch, the number
     of commits and files, each commit's subject, the
     size of the diff, and the `git log --patch` command that shows every commit message and every text change
     against the remote's main (a binary file is named, not shown, and a merge commit's own changes are not). A card
     that names anything protected is answered only by the owner's own press in his DM with a fresh code from his
     authenticator app, and that press is the keel's
     acknowledgement for that head's merge ([design/self-one-press.md](design/self-one-press.md)). The
     join sends nothing until the owner says yes. A yes is for that commit only. A no holds the branch, and it is
     not asked about again. No answer waits, across nights and restarts. No time limit, setting, retry or restart
     answers the card. While it waits, the loop goes on building and reviewing, and no later branch joins before it;
  5. the join lock;
  6. a plain, signed `--no-ff` merge;
  7. `main`'s gate with the benches;
  8. the push, never forced.

  Before step 1, a branch that no longer merges into `main`'s tip (it moved while the change waited) is not reviewed: it goes
  back to its builder with `main` merged into a working copy of it, to resolve what clashes, and is checked again. That is no
  try; a third conflict of one item fails it.

  **Libraries** ([`design/self-dependencies.md`](design/self-dependencies.md)): the builder's own commands may reach the
  cargo and npm registries (a closed list of three hosts, `rsi/deps/hosts.rs`) and keep what they download in a package
  cache of their own, which no gate reads. A gate builds only what its lock files name (cargo runs `--offline`). Before the gate of a branch whose lock files differ
  from main's, the daemon fetches exactly the packages those files name, from the registries, each checked against its
  lock file's checksum, and the gate reads them from there. A dependency from any other source (a git URL, another
  registry, a path outside the tree, a `[patch]` or `[source]`) is refused, with the reason. A change of dependencies
  is named on the owner's card (the keel list below).
- **It installs the join** and tells the owner what changed, why, the numbers, the cost, and the one-command revert.
  A regression within a day of a self-join reverts it.
  - It installs only where it can write the directory the service runs from, which it reads from the unit
    (`rsi/join/layout.rs`). The unit leaves a marker naming the join, and the new daemon checks its own commit against
    it: `self.install.verified`, or `self.install.mismatch` and a note to the owner.
  - Where the service runs a root-owned build, it copies nothing and restarts nothing, records
    `self.install.not_installed`, and tells the owner once that the change is joined and not installed, with the one
    step ([setup.md](setup.md#a-root-owned-install)). `self pipeline`, `self log` and `health` never call such a build
    done.

### What it never does without the owner's yes (the hard keel)

- delete or loosen a test, budget or ceiling;
- bump the store format;
- change security, policy, secrets, permissions or IAM;
- raise a spend limit;
- add, remove or change a library: any package a lock file (`Cargo.lock`, `cockpit/package-lock.json`) names, shown on
  the card with its old and new version and where it comes from (`rsi/join/dependencies.rs`);
- resume after the kill switch.

Since issue 111 nothing here is held before the join: a branch that touches any of these is built, reviewed and gated
like any other, and its publish card names each one; the owner's press in his DM is his yes. A merge that main's keel
guard still stops (a finding the card did not name, or a file the merge holds otherwise than the pressed head) is held
with its card. The rest of the queue goes on.

### The brakes

- `[self] mode = "off"`, the default, runs nothing self-directed.
- `theseus self halt` stops everything at once and may come from anyone. Only the owner's `theseus self resume`
  releases it, and a store that has never seen a resume is halted.
- `[self.budget]` sets a spend line per branch and per day, for all self-improvement together. Raising either is keel.
- A capacity guard: a build starts only when there is a free slot, free disk, low memory pressure, and an unsaturated host (the
  five-minute load average under two runnable tasks a core; CPU *pressure* is shown, not held on: its `some` line
  reads busy on a host with idle cores, and the system-wide `full` line is always zero). A hold on the slots names
  the trees that hold them.
- Its heavy compiles take turns (issue 171, `rsi/turns.rs`): a gate, the planted check, tests run again, an install's build, the
  check before a gate, and a builder's or a reviewer's own `cargo` command. One runs at a time, the first that asked first; a
  second beside it only where the memory that is available would hold both at their largest, 13 GB each. The wait uses up none of
  the time a command or a turn has, and says what it waits for: in the command's result, and in `theseus self pipeline`. A build in
  a conversation of the owner's waits for no turn, and the loop's wait for it.
- A cap on tries: an item has three (`rsi/backlog/attempts.rs`: a red gate, a rejecting review, or a build that died
  with no gate; a gate that never judged the code is none, and an aborted gate, exit 75, is run again twice at most, free, and
  one that still aborts is a red of its item, one try and no part of the kill switch's count; a red suite's failures,
  ten at most and those the change reaches included, run again alone, and all passing is green over a recorded flake
  that the next night files as an item to fix (issue 112, `rsi/rerun.rs`)). The try that reaches it fails the item with every reason
  and one notice, and it waits for `theseus self retry`. A red inside twelve hours of another for the item is not posted
  again; the note lists it.
- No build starts on a red main: the newest recorded whole gate of the commit main is at failed (the gate-times log). A
  later green gate of that commit lifts it, and so does main moving on. No record means nothing is known.
- `theseus self set-aside ITEM` stops one item and forbids nothing, where `drop` forbids its cause for good;
  `theseus self bring-back ITEM` puts it back. Both are the owner's.
- `theseus self revert` undoes a self-join (the gate runs on the revert) and drops its item for good. A revert's push
  is not asked: it publishes main with a merge the owner already said yes to undone, and carries no session's text.
- Everything is visible: `theseus self log`, `self pipeline`, `self backlog` and `self branches`, a morning notice,
  and a weekly digest.

## Branch hygiene

The public repository shows `main` and the branches in flight, and nothing else.

- A branch is deleted, remote and local, when it joins, and its worktree and build directory go with it.
- A branch that will not join (superseded, abandoned, or rejected twice) is archived first, as a pushed tag
  `archive/<branch>-<YYYYMMDD>`, then deleted, with a note on its issue saying why. Unmerged work the owner may still
  want is put to him by name; a branch he said to keep stays.
- Never delete a branch or worktree you did not create.
- Lanes are `fix/*`, `feat/*` and `docs/*`, land trains `land/*`, cloud rows `cloud/*`, Theseus's own branches
  `self/*`.
- Nothing is ever force-pushed to `main`.

## Benchmarks

Benchmarks measure Theseus against the other agent harnesses, and against itself. How to run them is in
[`bench/README.md`](../bench/README.md); every run's report is in [`benchmarks/`](benchmarks/README.md).

- **Every run gets a report**, whatever its size, including the runs that disappoint. A run is not finished until its
  report has joined.
  - The report is named `<date>-<suite>[-<slug>].md`, with its data (`.json`, `.csv`) and figures beside it.
  - It has ten sections: the answer first, a table at a glance, the question, the setup, results, analysis, threats to
    validity, what it cost, reproduction, and data.
  - Rates carry Wilson 95 % intervals; paired comparisons use exact McNemar tests.
- **Improve, never max.** After each run, ask what it says about real use, and fix that. A change that helps only a
  benchmark is a loss even when the score moves: no task-specific prompt, no special case for a harness, no tuning on
  held-out tasks.
- **Harness against harness.** Theseus, routing its own models, runs against each rival harness on that harness's best
  model: broad first, then the top three against Theseus in depth. Each tier sets one effort level for every harness.
- **Every report that routes models carries a model-selection section**: the share of calls and spend by model and by
  model origin, and the judge's verdicts on what data each model may see.
- **Frozen builds.** A run names the commit it measured. A version's benchmarks run on its freeze commit.
- **Spend is capped** per run and per host before the run starts. Benchmark hosts stop themselves at a fixed deadline,
  and an idle-stop acts only on a host that runs no benchmark. Data transfer costs money too, so watch it like
  compute.
- **The gate's timing benches** (lifecycle, jobs, turn) are a different thing: budgets, not comparisons. Their history
  is kept. An A/B of two builds runs interleaved, inside one hold of the gate lock, so both arms see the same machine,
  and each arm uses its own bench driver.

## The docs that move with the code

- **The issue** is a step's record: its lines, the owner's decisions, and what landed. A design note under
  `docs/design/<topic>.md`, indexed in its README, carries what the step built, measured and left open.
- **The spec** (`docs/spec/`) is the source of truth for what Theseus is meant to be. A step that changes what it
  specifies amends it. Part III, the as-built record, runs to v0.92.
- **`status.md`** says what works today and what is next. Its first line names the workspace version and the newest
  tag, and the gate holds it to them.
- **The README stays stable**: what Theseus is and why. What changes goes in `status.md`.
- **`AGENTS.md` files** carry what a step taught that the next agent needs. Put it in the nearest directory's file, in
  the same commit or in the step's docs commit. Every path and command an `AGENTS.md` names must exist.
- **Times come from the clock** (`date`), never from a guess.
- **The repository is public.** No person's name (write "the owner"), no private paths, no hostnames or account ids,
  and no secrets or vault names. A scrub check runs over the whole of `README.md` and `docs/` before docs land, not
  only over the diff.

## Commits

- **Signed** (`git commit -S`), one per green sub-step, each made after the gate.
- **Subject:** `area: what changed (<issue>)`, with the area in lower case (`kernel`, `store`, `cli`, `docs`, …). A
  join's fix is `join fix: … (<issue>)`.
- **Body:** what changed and why, in plain words.
- **A trailer names the agent** that wrote it, so the history says who built what.
- **Keel trailers** only on the owner's quoted yes ([The keel](#the-keel)).
- **Prose comes from a file** (`git commit -F`), never from a heredoc in a command line.

## Models and roles

- **Coding** is done by a strong coding model: routine work on a mid-tier model (Sonnet-class), hard work (an
  unexplained red, a race, a design question, a conflicted merge) on the strongest (Opus-class).
- **Design** uses the strongest reasoning models.
- **A reviewer never runs on the same model as the author**, and by default runs on another provider's model.
- **Model origin is a data rule.** Private, personal or confidential content goes only to models whose origin the
  owner allows. Theseus judges this by the content, counts by the model's origin (not its host), and fails closed.
