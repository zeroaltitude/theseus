# AGENTS.md: programming Theseus

The guide for any agent that works on this repository: Theseus itself, Claude Code, Codex, or another. It holds the
map and the rules, and links out for the depth. Read it whole before your first change. Then read the `AGENTS.md` of
every directory you touch (listed under "The map"): each says what is there, its invariants, its tests, and its traps.
Asked to set Theseus up for somebody, and not to change it? That is [`docs/agent-setup.md`](docs/agent-setup.md), and nothing here.

## How we work: `docs/working-agreement.md`

**Read [`docs/working-agreement.md`](docs/working-agreement.md) before your first change.** It holds the process
this file only sketches: GitHub issues as the sole record (both statuses kept in step), milestones, lanes (never
remove what you did not create), the worker machine (it holds no secret), review under the impact rule, the keel and
the owner's signed ack (never sign for him), installs, budgets never loosened, packs and
benchmarks, signing, and the public-repository rules.

## What Theseus is, and where the truth lives

Theseus is a durable agent runtime in Rust: `theseusd`, a daemon that owns the turn loop, the tools, and a write-ahead
log of everything it does; `theseus`, a thin CLI over the daemon's JSON-RPC protocol; and the cockpit, the web app
the daemon serves. AI agents build it in small, reviewed steps.

- **The spec, `docs/spec/`**, is the source of truth: *The Ship of Theseus* in chapters of under about 150 KB, so read
  a chapter whole. Start at its index, `docs/spec/README.md`, which says what each chapter holds and how they fit
  together (`docs/the-ship-of-theseus.md`, the one file until v0.79, now points there). Part I is the specification
  (§1 settled decisions, §2 principles, §9 budgets), Part II the plan (P0 holds the standing rules), and Part III the
  record: one item per step, with what it built, how it was proven, where it diverged, and what it left open.
- **`docs/status.md`**: what works today, what is being wired in, and the roadmap.
- **`docs/design/`**, indexed in its README: `roadmap-v2.md` (every step, by "row"), `roadmap-v1.1.md` (the week
  after v1), `stage2-operator-surfaces.md`, `aws-toolset.md`, `m4-boundaries.md`, `m5-judgment.md`, `m6-memory.md`,
  `m7-surface.md`, and `review-2.md`.
- **`docs/technical-overview.md`**: the core in depth, with commands to see each part work.

## The map

### Crates

One line each; a crate's key modules and its readers are in its own `AGENTS.md`.

- `theseus-protocol`: The wire types (JSON-RPC 2.0 over NDJSON). Types only: no runtime, no clock.
- `theseus-store`: The keel: a WAL of checksummed atomic frames (the truth), and a redb index rebuilt from it.
- `theseus-kernel`: The durable kernel: executions, actions, completions, the spool, budgets, locks, tasks, wakes, stops, the outbox's actions, the job wrapper.
- `theseus-tools`: Toollets: `fs.*`, `git.diff`, `git.log`, `text.diff`, and `proc.run`'s spec.
- `theseus-files`: Files people give the model, read for it: a PDF's pages, text, and parts; Office, OpenDocument,
  EPUB, RTF, and notebooks as sections; archives; ffmpeg and tesseract when present. Each conversion runs in a
  child with a time limit and a memory cap.
- `theseus-core`: The agent: config, secrets, the turn, the compiler, tool calls and the gate, the RPC server, the push, the outbox, telemetry, AWS's accounts and tools.
- `theseus-aws-catalog`, `theseus-aws`: Every AWS operation's model, and one caller for all six protocols (the AWS design, §3.1).
- `theseus-discord`: The Discord binding, in-process; it acts through the protocol.
- `theseus-ontology`: The ontology's pure types (M4 §2.8): the kinds table, categories, guidance, memberships, and
  the compile walk's composition. No store, no policy; theseus-core keeps its records and runs the walk (21b).
- `theseus-sandbox`: L1: a job in its own namespaces under seccomp, with no cgroup of its own; the egress proxy (wired at 18c)
- `theseusd`: The daemon: serving, `job-wrapper`, `job-sandbox`, `check`, `restore`, `install`, the web server.
- `theseus`: The CLI, and its library `theseus_client` (client, render), which the terminal UI shares.
- `theseus-tui`: The terminal UI: every session in a sidebar, what needs you answered inline, a session's history and input line. A protocol client.
- `theseus-index`: The index tender (M6): a child of the daemon that follows the WAL read-only into BM25, exact entities, and vectors, and answers on `<state>/index/sock`. An installed binary of its own, beside `theseusd`.
- `theseus-mcp`: The Model Context Protocol by hand: the client the core's MCP board reads (36b), a fake server, and Theseus's own server (feature `server`, wired at 41b).
- `theseus-root-install`: A privileged helper beside the binaries: copies the four programs of one commit from a fixed staging directory into a root-owned directory, and does nothing else (issue 22; `docs/root-install.md`).
- `theseus-follow`: The WAL follower: a store's log read from outside the process that writes it, from a cursor, woken by inotify.
- `theseus-exam`: A tool beside the binaries: M6's memory exam, one scratch daemon per `[memory] arm`, and its report.
- `theseus-sim`: A tool beside the binaries: the crash test, `kernel-sim`, the lifecycle bench and its history, fake Discord and model servers, and the Discord proof.

- `theseus-judge`: Jev, the typed judgments: the client, the bands, batching, the breaker, and the packs (`packs/`).
- `theseus-memory`: recall's science as pure logic: filters, FSRS-6 retention, spreading activation.
- `theseus-aws-guard`: the AWS guardrails, one list with two enforcers.
- `theseus-google`, `theseus-lsp`, `theseus-voice`: the Google Workspace client, the LSP client, the voice engine.
- `theseus-lspd`: the language-server broker, a service of its own that the daemon connects to and never starts, and `theseus lsp setup`, which sets it up (`docs/lsp-service.md`).

No crate is reserved today; one merged ahead of its reader says so with `reserved_for` in its manifest.

### Directories

- **`cockpit/`**: the cockpit, the daemon's web UI, served at `/`. Its build is not committed.
- **`scripts/`**: `gate.sh`, the commit gate, and `smoke.sh`, an end-to-end check with real secrets and real models.
- **`infra/aws/`**: the CloudFormation templates for Theseus's AWS account, with their stack policies and
  `check.sh` (see its README).
- **`docs/`**: the spec in chapters, `spec/` (its PDF is rendered and sent, never committed), `status.md`,
  `technical-overview.md`, `design/`, `research/`, and `notes/`.
- **At the root**: `deny.toml` (permissive licences only; each ignored advisory gives its reason; a duplicated crate version is skipped by name, with who pulls it),
  `rust-toolchain.toml` (one exact release), `clippy.toml` (shape), `.cargo/config.toml` (the musl target),
  `.config/nextest.toml` (a hung test dies at two minutes; named flaky tests retry), and `.github/workflows/ci.yml`.

Directory guides: each crate, `cockpit`, and `scripts` has an `AGENTS.md`.

### Generated files: never edit them by hand

- **`cockpit/src/protocol.gen/`**: the cockpit's TypeScript, written from the Rust types by theseus-protocol's test
  `the_cockpits_types_are_generated_from_the_rust_ones`. `git add` what it writes; the gate fails when it is stale.
- **`crates/theseusd/cockpit/dist/`**: the cockpit's build, ignored by git and embedded when present. `scripts/build.sh`
  builds it before cargo and stops without it. The gate builds it before the suite, whose tests of `/` read it.
- **`Cargo.lock`**: regenerated, never merged by hand.

### Where the big things live

The kernel, the store, the turn, the compiler, tool calls, the RPC layer, facts, the push, the outbox, the config, L1,
and the index tender: see "Where the big things live" in `crates/theseus-core/AGENTS.md`.

## The principles that bind code

Each is a requirement, with its spec section.

- **FAST** (§2, §9). The lifecycle budgets (start to answering under 50 ms, clean shutdown 100, crash and restart
  150, a binary swap 200) fail the gate as a test does. Serve first: nothing before the socket answers waits on the
  network, a model, an index rebuild, or work that grows with history. The start path writes one frame of its own,
  and any other write goes after serving. New startup work lands with its bench row.
- **EXQUISITE VISIBILITY** (§2, P2b). Every turn, loop, call, judgment, and completion is timed and attributed as it
  happens, in the record. A new kind of work lands as facts (its row, its notification, its lines, its span in one
  type), never as hand-written channels, with its metric on the same commit.
- **Event-driven** (§1, "Execution model"; §2, QUIET BY CONSTRUCTION). No in-flight state lives only in memory: every
  dispatched thing is a WAL record with a correlation id, and its completion arrives as an event. No busy loops.
- **The WAL and frames** (§6; Part III F2). The WAL is the truth, and every index a projection of it. A kernel method,
  or a kernel transaction (`Kernel::frame`), writes exactly one frame, and a fact lands in one frame with the rows
  that describe it. A plain one-loop turn writes 4 frames (its admission rides its input's): `tests_m3::a_plain_turn_stays_within_its_frame_budget`
  holds it in the core, `bench turn` at the daemon.
- **Append-only** (§2). The record only grows: compaction, supersession, and forgetting are new records. Payload
  erasure (§5.6) is the one receipted exception.
- **The reader rule** (P0, rule 3). Nothing is declared without its reader: a crate, protocol method,
  notification, edge kind, or label lands with what reads it, or with a marker naming the row that brings it.
  `tests_registry` in theseus-core enforces it, and the gate runs it first. A ledger kind (`LedgerKind`) is declared
  by being written; the same test fails a kind nothing writes.
- **The store's version rule** (P5b; Part III F4a). The store has one format number,
  `MANIFEST_FORMAT`. Any step that adds a field to a stored record, or changes the frame or record encoding, bumps
  it, with a reader for the old layout and a sample of it in theseus-core's `tests_layouts`, its old bytes a literal
  (Item 61). A build refuses a store newer than it knows. The number is assigned when a step lands on `main`.
- **A typed protocol** (§1, "Wire protocol"; §3.18; Item 30). Every client, the CLI, Discord, and the cockpit
  included, reaches the core only through the protocol. Each wire shape has one Rust definition, and the TypeScript is
  generated from it.
- **Opinionated** (§2, OPINIONATED and NATIVE FIRST). One blessed path and few knobs: no plugin architecture, and no
  hooks (deleted in A3b). A new capability is a native toollet unless a written reason says it can't be. "Ruthlessly
  remove complexity" (the owner, A3b).
- **Jev in the core** (§2, JEV IN THE LOOP; §3.7). Judgments are typed questions inside the loop, recorded with
  their probabilities and outcomes; each decides something, or is not asked (issue 176). Jev is never the only guard on safety, and the
  deterministic controls (`/stop`, budgets) bypass it.
- **The security posture** (§1, "Secrets"; §2, NOTIFY OVER BLOCK; §3.9; §3.19).
  - Secrets live in 1Password, named by `op://` reference: the recommended source. Where there is no vault (a
    container, CI), a `[secrets]` entry may be `env:NAME` or `file:PATH` instead, and `theseusd check` and health
    name each such secret. Never print, log, or store a value.
  - The gate never refuses, and never guesses what a command does: each tool has a posture (`open`, `notify`, or
    `approve`), and the floor asks for every access to a secret and every write of Theseus's own text (a read
    of its own text follows the posture and is told, issue 146).
  - Approvals come from the operator, in a private place (the place rule). The CLI refuses an answer,
    an undo of a tightening, a trust, a publish, and the AWS bootstrap inside a job (its `THESEUS_SESSION`), saying
    why and that the operator runs it from their own shell. That is a speed bump, said honestly: an L0 job can strip
    its environment, or talk to the socket itself. L1, whose view hides the socket, is the boundary.
  - The config copy acts (§3.19, as amended). A start serves from its copy of the vault's note and acts
    on it at once when the copy is the one the daemon wrote: as the daemon writes it, it records its sha256 in the
    store. A copy edited since is not used, and that start reads the vault first. After serving, the vault is read
    once: a changed note rewrites the copy and restarts the daemon onto it; a note that changed again, one that does
    not load, or a vault that does not answer is said in health, and the copy keeps serving. The digest is a light
    check, not a boundary: a job that can write the copy can write the store while the daemon is down.
  - Outside text is marked, not held: a result from a page, a search, an MCP server marked `external` or a job that
    reached a host beyond `[sandbox] egress` carries the marker. An item that seems to steer carries the `injection` label: the operator is
    told once, the model beside the item, and nothing stands on the conversation (`docs/design/item-labels.md`).
  - Money is a gate: every call reserves its worst case before it runs.

## The principles discovered while building it

Each traces to the Part III item that taught it.

- **Tests first, and goldens before a move.** A fix starts from a failing test (A3b's cut 5; Item 26). A refactor
  starts with goldens of today's behaviour and ends byte-identical (Item 30; A3b's output-diff probe).
- **Prove each fix against a planted revert.** Switch the fix off, see its test fail as the bug did, and put the file
  back with a fresh mtime (`touch` it), or cargo keeps the reverted build (Items 12, 13, 25, and 34).
- **A live check on a scratch daemon** of the step's build, for every step that changes behaviour (every item
  since A3), on a fresh state dir or a copy of the store, never the operator's own.
- **Never block a runtime worker** on a sleep or a blocking wait: use tokio's timer. Compute goes to the CPU pool,
  and network waits to async tools (F3; Items 5 and 25). A wait for the disk, or for a lock held across it, goes
  through `theseus_store::blocking`, which hands the worker's role to another thread first.
- **One observer, not a publish at every site** (`Kernel::observe`, Item 33).
- **A wait owned by the daemon** (`session.wait`), not a client's poll (Item 33).
- **Invented names in fixtures, tests, and commits.** The repository is public (Item 16).
- **Read what the provider says, not only the estimate**: its token counts, its refusals, and its served model
  (Items 26, 31, and 34).
- **A race is reproduced under load before it is fixed.** Priority, not count, makes the load: loops at a lower
  nice than the test. Prove "waits for nothing" on tokio's paused clock instead of timing it (Items 31 and 35).
- **Detection written by hand can't be finished.** Tell the operator what ran instead (A3b, the reversal).
- **Hermetic tests.** A fixture never inherits the operator's global config, git's included (Item 7).
- **Never delete what can't be rebuilt.** Move it aside, as a bad index becomes `index.redb.bad-<ms>` (Item 17).
- **What must be seen is durable; live progress is best effort** (Item 6).
- **An attempt that may have run is unknown,** never "not sent" (Item 18).
- **One command, one effect** (Item 9).
- **Words that tell the truth.** A cut result says what it left out and how to get it, and a listing names its
  scope (Item 21; §3.24).
- **Choose the rule before the data.** Fix a choice rule before the grid runs, and ask held-out data once (Item 24).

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

- **The main tree and the lanes.** The main working tree stays on `main` and nobody develops in it. A change is
  written in a lane:
  - a worktree outside the main tree, on `fix/`, `feat/` or `docs/<slug>`, from a fresh `origin/main`;
  - with one build directory for the branch, never the main tree's `target/` (one shared by two worktrees poisons both):
    its own `target/`, or a `CARGO_TARGET_DIR` named for the branch with a `target` symlink (the gate runs
    `target/debug/theseus-sim`). Each try, fix and review of the branch uses that one;
  - inside its own crate or directory. Shared files change only at a land: `scripts/gate.sh`, `deny.toml`,
    the cockpit's routes (`cockpit/src/main.tsx`) and `cockpit/src/protocol.ts`, the CLI's `main.rs`, and any
    dispatch `match` (except the line adding a lane's crate to the workspace's `members`).

  A lane pushes only its own branch. Branches are joined by plain signed merges, never a rebase. Never remove a worktree or branch you did not create.
- **Before the first push**, scrub the range (head ref first, base second) and read the output, not the exit code: a
  published object stays published (`docs/working-agreement.md` §12). Run the precheck (its §5) before any gate.
- **The gate** runs once, on the tree that lands: `scripts/gate.sh && …`, with benches. A lane and an integration
  branch run the precheck and targeted tests, not the gate. The gate takes the shared lock itself, so never wrap it in
  `flock` or `theseus-quiet.sh`. Chain with `&&`, never `;`. Its first phases need no build: the door (when this
  tree's `gate.sh` is not origin/main's, main's copy judges the tree first) and the keel guard (a guarded file, or a
  raised budget, cap or ceiling, or a loosened CI step fails unless a commit signed by the owner's key in
  `scripts/keel-signers` carries the `Keel:` ack; for work that `work.land` lands, his request is that word instead,
  `docs/design/landing.md`; a removed or changed test fails nothing and is named, and the reviewer, or with no review the
  author, answers for each by name, issue 174). A land starts
  main's copy of the gate itself. `scripts/AGENTS.md` has the rest.
- **Commits** are signed (`git commit -S`), one per green sub-step. The subject is `area: what changed (issue N)`,
  the area in lower case (`kernel`, `cli`, `docs`, …); the body says what changed and why. A trailer names the agent, as `Co-Authored-By: Tabitha/Claude <noreply@anthropic.com>` does, or the
  pilot's `Co-Authored-By: Theseus (Claude Opus 5.5) <noreply@anthropic.com>`.
- **A merge conflict** is resolved by what each side meant: read both against the merge-base
  (`git diff $(git merge-base HEAD MERGE_HEAD) HEAD -- <file>`, then the same to `MERGE_HEAD`), keep both intents, and at
  the end diff each file against `main`, so that nothing of either side is lost.
- **A review is the decision of the model in charge**, made for each branch and said with its reason; with nothing said,
  there is one, by another session on a different model, under the impact rule (two rounds at most;
  `docs/working-agreement.md` §6). The step's record is its GitHub issue, plus a design note
  under `docs/design/` and the nearest `AGENTS.md` where it taught something. Take every time from `date`.
- **Installing** is the owner's call. His request for a piece of work is his go for it: Theseus's own turns land and install it with
  `work.land`, each piece as soon as it is right. A builder outside Theseus never installs
  (`docs/development.md`, "Installing", has the steps; `scripts/setup.sh` goes from a checkout to a running service).
  A running daemon survives the binary swap. It runs the `theseus-index` beside its own binary, and a running tender
  keeps its old image until it restarts.
- **The README stays stable.** It says what Theseus is and why. What changes goes in `docs/status.md`.
- **The config is the operator's**: `/etc/theseus/theseus.toml` (unless `~/.theseus/theseus.toml` exists) or a vault
  note, holding only what differs from the defaults; secrets are `op://` references. Every key has a default in the
  template (`crates/theseus-core/config/theseus.example.toml`), and the loader rejects unknown keys.

## This machine

Theseus is edited on one WSL2 workstation, beside the operator's own running daemon and other agents' work. Builds,
clippy, targeted tests and gates run on a worker machine that holds no secret (`docs/working-agreement.md` §4).
The scratch daemon's rules and ports, the disk, sccache, and shell traps are in "This machine" in
`scripts/RELEASES.md`. Run tests only through `scripts/routine-test.sh` or the gate.

- **The operator's daemon** runs as the user service `theseusd.service` on `~/.theseus`, its default socket, port 7433. Never
  touch it: no signal, no connection to its socket or port, and never a copy of its bindings file (two daemons would
  answer on Discord). Kill only the pids you started, never by name with `pkill` or `killall`.
- **Your own scratch daemon** has `--scratch` (without it, one that lacks a key Theseus needs answers nothing:
  `docs/design/needs.md`) and its own `--config`, `--socket`, and `--state-dir`, on a fresh state dir or a copy of
  the operator's store alone; stop it with `theseus --socket <its socket> shutdown`.

## Keeping these files current

- A step that teaches something durable updates the nearest `AGENTS.md`, or this one, in the same commit or in the
  step's docs commit. Each review checks the `AGENTS.md` files, as it checks Part III and `docs/status.md`.
- Every path and command named here exists. A rename updates it.
- Keep this file under 20 KB. A developing session carries it whole in every turn's system block. Put depth in the
  spec, the design docs, or a directory's `AGENTS.md`, which an agent reads when it works there.
