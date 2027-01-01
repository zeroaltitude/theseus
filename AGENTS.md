# AGENTS.md: programming Theseus

The guide for any agent that works on this repository: Theseus itself, Claude Code, Codex, or another. Read it whole before
your first change, then the `AGENTS.md` of every directory you touch: what lives there, and the mistakes that are easy to
make and dear. Each module's own doc comment holds its depth.
Asked to set Theseus up for somebody, and not to change it? That is [`docs/agent-setup.md`](docs/agent-setup.md), and nothing here.

## How we work: `docs/working-agreement.md`

**Read [`docs/working-agreement.md`](docs/working-agreement.md) before your first change.** It holds the process: GitHub issues
as the sole record, lanes, the worker machine, review under the impact rule, the keel and the owner's signed ack (never sign
for him), installs, budgets, packs and benchmarks, signing, and the public-repository rules.

## What Theseus is, and where the truth lives

A durable agent runtime in Rust: `theseusd`, a daemon that owns the turn loop, the tools, and a write-ahead log of everything
it does; `theseus`, a thin CLI over its JSON-RPC protocol; and the cockpit, the web app the daemon serves.

- **The spec, `docs/spec/`**, is the source of truth; start at its `README.md`. Part I is the specification (§1 settled
  decisions, §2 principles, §9 budgets), Part II the plan, Part III the record. "Item N" and "§N" in the code point there.
- **`docs/status.md`**: what works today. **`docs/design/`**: a note a subject, indexed in its README.
  **`docs/technical-overview.md`**: the core in depth.

## The map

- `theseus-protocol`: the wire types (JSON-RPC 2.0 over NDJSON). No runtime, no clock.
- `theseus-store`: the WAL of checksummed atomic frames (the truth), and a redb index rebuilt from it.
- `theseus-kernel`: executions, actions, completions, budgets, locks, tasks, wakes, stops, the outbox, the job wrapper.
- `theseus-core`: the agent: config, secrets, the turn, the compiler, tool calls and the gate, the RPC server, the push.
- `theseus-tools`: toollets (`fs.*`, `git.*`, `text.diff`, `proc.run`'s spec). `theseus-files`: files people give the model.
- `theseus-sandbox`: L1, a job in its own namespaces under seccomp, and the egress proxy.
- `theseus-judge`: Jev's client and packs. `theseus-memory`: recall's science, pure. `theseus-ontology`: its types, pure.
- `theseus-index`: the index tender, a child process. `theseus-follow`: the WAL follower it reads through.
- `theseus-discord`: the Discord binding. `theseus-voice`: the voice engine.
- `theseusd`: the daemon. `theseus`: the CLI and the library `theseus_client`. `theseus-tui`: the terminal UI.
- `theseus-mcp`, `theseus-lsp`, `theseus-google`, `theseus-aws`, `theseus-aws-catalog`: clients written by hand.
  `theseus-aws-guard`: the AWS guardrails. `theseus-lspd`: the language-server broker, a service of its own.
- `theseus-root-install`: the one privileged helper. `theseus-exam`, `theseus-sim`: tools beside the binaries.
- **`cockpit/`**: the web UI. **`scripts/`**: the gate and its helpers. **`infra/aws/`**: CloudFormation templates.
- **At the root**: `deny.toml` (permissive licences only), `rust-toolchain.toml`, `clippy.toml` (shape),
  `.config/nextest.toml` (a hung test dies at two minutes; named flaky tests retry), `.github/workflows/ci.yml`.

Where the kernel, the turn, the compiler, the gate and the rest live inside the core: "Where the big things live" in
`crates/theseus-core/AGENTS.md`.

**Generated: never edit by hand.** `cockpit/src/protocol.gen/` (theseus-protocol's test writes it: `git add` it, or the gate
fails), `crates/theseusd/cockpit/dist/` (the cockpit's build, ignored by git), and `Cargo.lock` (regenerate, never merge).

## The principles that bind code

- **FAST** (§9). Start to answering under 50 ms, clean shutdown 100, crash and restart 150, a binary swap 200: the gate fails
  on them. Nothing before the socket answers waits on the network, a model, an index rebuild, or work that grows with
  history. New startup work lands with its bench row.
- **Every kind of work is a fact** (§2): its row, notification, lines, span and metric in one type, on the same commit, never
  hand-written channels. The owner sees everything because nothing is told by hand.
- **Event-driven** (§1). No in-flight state lives only in memory: a dispatched thing is a WAL record, its completion an event.
  No busy loops, no polls: a wait is the daemon's (`session.wait`).
- **One frame.** A kernel method or transaction writes exactly one frame, with the rows that describe it, so a crash never
  leaves a half state. A plain turn writes 4, and tests and a bench hold it.
- **Append-only.** Compaction, supersession and forgetting are new records. Payload erasure (§5.6) is the one exception.
- **The reader rule** (P0). Nothing is declared without what reads it, or a marker naming what brings it: `tests_registry`.
- **The store's version rule.** A new field in a stored record, or a changed encoding, bumps `MANIFEST_FORMAT`, with a reader
  for the old layout and a literal sample of it in `tests_layouts`. A missed bump loses the owner's history silently.
- **A typed protocol.** Every client reaches the core only through it. One Rust definition a wire shape.
- **Opinionated.** One blessed path and few knobs: no plugin architecture, no hooks. A new capability is a native toollet
  unless a written reason says it can't be. Ruthlessly remove complexity.
- **Jev in the core** (§3.7). A judgment decides something, or is not asked. Jev is never the only guard on safety, and
  `/stop` and budgets bypass it. What is private is Jev's to judge, never a pattern's.
- **Security.** Never print, log, or put a secret's value in an error. The gate never refuses and never guesses what a command
  does: it asks or tells. Approvals come from the owner, in a private place. An L0 job can reach the socket, so the CLI's
  refusals inside a job are a speed bump; L1 is the boundary. Outside text is marked, not held. Every call that costs
  reserves its worst case first.

## The principles discovered while building it

- **Tests first, and goldens before a move.** A fix starts from a failing test; a refactor ends byte-identical (Item 30).
- **Prove each fix against a planted revert**, and put the file back with a fresh mtime (`touch`), or cargo keeps the
  reverted build.
- **A live check on a scratch daemon** for every change of behaviour, never on the operator's own state.
- **Never block a runtime worker.** Waits use tokio's timer, compute the CPU pool, disk waits `theseus_store::blocking`.
- **Hermetic tests** (Item 7). A fixture inherits no global config, git's included: a locked signing key once failed the gate.
- **Invented names in fixtures, tests, and commits** (Item 16). The repository is public.
- **Read what the provider says, not only the estimate**: its token counts, refusals, and served model.
- **A race is reproduced under load before it is fixed**: loops at a lower nice than the test. Prove "waits for nothing" on
  tokio's paused clock, not by timing.
- **Detection written by hand can't be finished.** Tell the operator what ran instead.
- **Never delete what can't be rebuilt.** Move it aside (Item 17).
- **What must be seen is durable; live progress is best effort** (Item 6).
- **An attempt that may have run is unknown,** never "not sent" (Item 18).
- **Words that tell the truth** (Item 21). A cut result says what it left out and how to get it.
- **Choose the rule before the data**, and ask held-out data once (Item 24).

## The workflow

### How we build Theseus

The owner's plan of 2026-12-31. A whole test run and a landing take about an hour, and only one lands at a time, so they are
paid once for a bundle. It holds for whoever runs the round, Theseus or another agent: **the runner**.

| Phase | What is done | Tests |
|---|---|---|
| **1. Coding** | All the work starts at once, one branch for each big idea | light: what changed |
| **2. Bundling** | Plan the bundles, then one integration branch for each | light, fast builds |
| **3. Iteration** | One review where the risk asks for it, the mends, one look at the mends | light, fast builds |
| **4. Merging** | For each bundle in turn: take in the newest `main`, lint, the whole suite, merge | everything, once |

Then one release build and **one install for the round**, the health check, and one message to the owner.

- **When coding ends:** no new branches come, or six are done, or the first one done has waited four hours. What is not done
  then joins the next round. A branch has a copy off its machine from its first commit, in a private repository: what
  nobody has judged for privacy yet is never pushed to the public one.
- **The bundling plan:** as few and as big bundles as can be, whose branches do not conflict in a way that matters. Look for
  conflicts of meaning too: does one take away what another uses? A bundle stays small enough to be read in one review, about
  5,000 changed lines without tests. What is risky (permissions, stored data, money, privacy) has a bundle of its own.
- **Care follows the risk, not who had the idea.** Say in one line which review a bundle gets, and why.
- **Debt may stay, as a ticket,** unless it touches correct operation, security, privacy, stored data or speed.
- **Nothing waits for a neighbour.** A branch that still fails after its mends leaves its bundle, and the bundle goes on. A
  bundle that fails steps aside, and the next one merges. Both are mended later in the same phase.
- **After the install:** not healthy means back to the version before, then the round's bundles one at a time.
- **Who mends:** the runner, with a notice to the owner. Two failed tries, or something only he can decide or open, go to him
  as one question, and everything else goes on.
- **The fast lane:** an urgent fix, or one small request, goes straight to merging.
- **Done** is live, and he has been told.

### Lanes and gates

- **A change is written in a lane**: a worktree outside the main tree, on `fix/`, `feat/` or `docs/<slug>`, from a fresh
  `origin/main`. The main tree stays on `main` and nobody develops in it. Never remove a worktree or branch you did not create.
- **One build directory for the branch**, never the main tree's `target/`: one shared by two worktrees poisons both. A
  `CARGO_TARGET_DIR` of its own needs a `target` symlink, since the gate runs `target/debug/theseus-sim`.
- **Shared files change only at a land**: `scripts/gate.sh`, `deny.toml`, `cockpit/src/main.tsx`, `cockpit/src/protocol.ts`, the
  CLI's `main.rs`, and any dispatch `match`. Two lanes that edit one undo each other.
- **Plain signed merges, never a rebase.** Resolve a conflict by what each side meant: read both against the merge-base, keep
  both intents, and at the end diff each file against `main`, so that nothing of either side is lost.
- **Before the first push**, scrub the range and read the output, not the exit code: a published object stays published
  (`docs/working-agreement.md` §12). Run the precheck (its §5) before any gate.
- **The gate** runs once, on the tree that lands: `scripts/gate.sh && …`. Chain with `&&`, never `;`, and never wrap it in
  `flock` or `theseus-quiet.sh`: it takes the lock itself. A lane runs the precheck and targeted tests. `scripts/AGENTS.md`.
- **The keel guard** fails a guarded file, a raised budget, cap or ceiling, or a loosened CI step without the owner's signed
  `Keel:` ack; for work that `work.land` lands, his request is that word (`docs/design/landing.md`). A removed or changed test
  is named, and the reviewer, or the author with no review, answers for each by name.
- **Commits** are signed (`git commit -S`), one per green sub-step: `area: what changed (issue N)`, the area in lower case, the
  body what and why, and a `Co-Authored-By:` trailer that names the agent.
- **Installing** is the owner's call, and his request for a piece of work is his go for it: Theseus's own turns land and
  install it with `work.land`. A builder outside Theseus never installs (`docs/development.md`, "Installing").
- **The README stays stable**: what changes goes in `docs/status.md`.
- **The config is the operator's**: `/etc/theseus/theseus.toml` (unless `~/.theseus/theseus.toml` exists) or a note in the vault, holding
  only what differs from the template, `crates/theseus-core/config/theseus.example.toml`. The loader rejects unknown keys.

## This machine

Edited on one WSL2 workstation, beside the operator's running daemon and other agents' work. Builds, clippy, tests and gates
run on a worker machine that holds no secret (`docs/working-agreement.md` §4), tests only through `scripts/routine-test.sh` or the
gate. The disk, sccache and shell traps are in `scripts/RELEASES.md`, "This machine".

- **The operator's daemon** is `theseusd.service` on `~/.theseus`, port 7433. Never touch it: no signal, no connection, never a
  copy of its bindings file (two daemons would answer on Discord). Kill only pids you started, never by name.
- **Your own scratch daemon** has `--scratch` and its own `--config`, `--socket` and `--state-dir`; stop it with
  `theseus --socket <its socket> shutdown`.

## Keeping these files current

These files are read whole, by every session, on every call: a line that stops no dear mistake costs money for ever.

- **What goes in**: a mistake that is easy to make and dear, in one or two lines, with the why in half a sentence.
- **What stays out**: history, build numbers, dates, what was removed, what the code says itself, and what a test or a type
  already holds. A module's doc comment holds its depth, `docs/design/` a subject's, git the past.
- **Limits**: this file under 20 KB, the core's under 400 lines, every other one under 200. To add a line, look for one to take out.
- Change a rule in place, never below the old one: two rules that disagree are worse than none. Every path named here exists.
