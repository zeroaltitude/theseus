# Theseus: technical overview

_My first agent harness, be gentle._ (the owner)

This was the repository's README until 2026-10-01; the new README is the plain-language introduction. This
overview covers the core as built through M3: the protocol, the store, the kernel, and the tool loop. Everything
built since is recorded milestone by milestone in the design document's Part III:
- the Daily Driver (Discord, approvals, tasks, wakes, the web tools, the secret broker);
- voice in a Discord call, with Deepgram: since 1.0.2 Deepgram Flux listens by default and decides where a turn
  ends (`[voice] stt_model = "nova-3"` is the fallback by config: the pause rules), replies are spoken sentence by
  sentence with a held barge-in, and voice notes are transcribed by pre-recorded nova-3 (Part III, Item 256);
- the lifecycle budgets;
- the hardening;
- the cockpit.

Design document: [`the-ship-of-theseus.md`](the-ship-of-theseus.md) (Part I specification, Part II build plan, Part III as built).

## What exists (M0 First light, then M1 Keel, M2 Kernel, and M3 First hands below)

Two static binaries and one protocol:

- **`theseusd`** — the server. Loads config, resolves its secrets in the background while it
  serves (from 1Password through a service account, or an `env:` or `file:` entry where there is
  no vault), opens the embedded store, and speaks the protocol on a Unix socket (daemon) or on
  stdin/stdout (spawned by a client).
- **`theseus`** — the CLI. A thin client that links only the protocol crate. Prompt from an
  argument or stdin, streamed reply on stdout, diagnostics on stderr, `--json` for machines.
- **The protocol** — JSON-RPC 2.0, one JSON object per line. Types in `crates/theseus-protocol`.
- **The web UI** — the cockpit, `http://127.0.0.1:7433/`, served from the binary (React, ECharts,
  React Flow; source in `cockpit/`). The browser is a protocol client over a WebSocket, with no
  privileged path (spec §3.14). It covers:
  - live instruments over the whole daemon, and a drill-down for every session: the transcript
    rebuilt from the store with tool cards, diffs, thinking, dollars, and inline **Approve /
    Decline** for anything that needs you, and the live turn as it streams;
  - an inspector for each tool call and each model call;
  - the actions, the ledger (its rows in words, by family or by kind, and the graph's nodes), the
    economics, and the systems: context compilations and what each turn's view laid, the tools with their postures, kernel state and the timed startup steps, every
    execution with its budget, and the model catalog.

  It follows the push, so what you see is what a restarted daemon would also see. An old
  `/cockpit/…` address redirects to the same page. It replaced the Observatory, the first web app,
  on 2026-10-03.

A turn is a tool loop: the session's history (compiled once, then appended to) goes to the
Anthropic Messages API with the toollets offered, tool calls go through the policy gate, and the
Advancer ends the turn when the model stops calling tools, a call waits for your confirmation, or
the loop cap is reached. To follow turns live, a client watches the session (`session.watch`,
`theseus watch`), which streams every turn event.

## Run it

1Password is the recommended source of every secret, through its service-account token. Where
there is no vault (a container, CI), a `[secrets]` entry may be `env:NAME` or `file:PATH` instead,
and `theseusd check` names each one that comes from outside the vault.

```bash
export OP_SERVICE_ACCOUNT_TOKEN=...           # or --op-token-file / THESEUS_OP_TOKEN_FILE
theseusd example-config --for-this-host > ~/.theseus/theseus.toml   # op:// references only, no values; edit them
#   every key has a default, so a config needs only what differs: `theseusd config --sparse` prints that cut
export THESEUS_CONFIG=~/.theseus/theseus.toml       # the default; or a 1Password note's op:// reference
theseusd check                                      # resolves every secret, then exits
theseusd &                                          # daemon on ~/.theseus/theseus.sock

theseus health
theseus ask "Say hello."                            # streamed
echo "Summarize: ..." | theseus ask --json          # pipelines
theseus --spawn ask "no daemon needed"              # spawns theseusd --stdio
theseus watch                                       # follow a session live
theseus shutdown
```

Exit codes: `0` ok, `1` server or provider error, `2` usage, `3` cannot connect.

Which certificate authorities Theseus trusts, as it stands (pinned by `crates/theseusd/tests/tls_roots.rs`):
every HTTPS call (model providers, AWS, Google, MCP servers, the judge) trusts the bundled list only, not your
machine's; the Discord gateway trusts the bundled list and your machine's; the voice gateway's socket trusts your
machine's alone. So a certificate authority only your machine knows works for Discord and is refused for a model
provider. Changing that is the owner's call.

Profiles and providers: a `[profiles.<name>]` entry is provider + model + max_tokens + system; exactly
one is **live** (`[model].live` at startup, `theseus profile use <name>` at runtime, `theseus profile release` to give it back, persisted across
restarts, also a selector in the web UI). `theseus ask -P glm "…"` runs one turn under another
profile without switching. Any endpoint that speaks the Anthropic Messages API is a
`[providers.<name>]` entry (`api_base`, `api_key_secret`, optional `timeouts`); Z.ai's GLM models
are in the example config. Raw `-p provider -m model` overrides still exist for experiments.
Secret references may end in `#label` to select one `label: value` line of a multi-line note.

OpenTelemetry is built in and off-wire until you point it somewhere:

```toml
[telemetry]
otlp_endpoint = "http://127.0.0.1:4318"   # any OTLP/HTTP collector: Collector, Tempo, Honeycomb, Datadog, ADOT
headers_secret = "honeycomb_key"          # optional; a [secrets] entry holding "x-honeycomb-team: …"
```

Each turn becomes one trace (turn > loops > provider.call with GenAI attributes, first_byte/first_token
events) with the exact timestamps the ledger recorded, plus metrics: `theseus.turns`, `theseus.tokens`,
`theseus.provider.errors`, `theseus.turn.duration_ms`, `theseus.provider.call.duration_ms`,
`theseus.provider.first_token_ms`, `theseus.cost.usd`, `theseus.tool.calls` (by tool).

Visibility: `theseus health` (totals), `theseus sessions list` (tokens per session),
`theseus ledger -n 20 [-k provider.call|provider.error|turn.ended]` (every row).

When the Claude API does not answer: four timeouts (connect 10 s, first byte 60 s, stream idle 60 s,
total 600 s; `[model.timeouts]` in config) end the call with a classified error (`timeout`, `network`,
`rate_limited`, `overloaded`, `server`, `auth`, `invalid_request`, `stream`, `truncated`). The turn
fails, the class and whether usage is unknown are ledgered and returned in `error.data`, and nothing
retries on its own.

## The keel (M1)

Storage is a WAL of checksummed atomic frames (the truth) plus a rebuildable index in `redb`
(`fjall` was measured against it and removed; spec §1, "Storage kernel"). Every append is durable when it returns; a
frame with several records commits all or none; recovery truncates a torn tail and refuses
corruption elsewhere; deleting the index loses nothing. A sync that fails cuts its frames back off the log, so a write
its caller was told failed never comes back after a restart, and a follower (the index's, the durability tender's)
meets such a cut as a rewind (since 2026-10-05, spec Part III Item 176). Concurrent appenders share one
`fdatasync` (**group commit**): sixteen writers get about seven times the frame throughput of one,
and a single writer pays exactly one sync per frame as before. Records carry an optional **scope**
(a session id) and the index keeps a per-scope position table, so a session's own records are one
range scan (§4.4b).

**The ledger's hash chain** (theseus-bmkxk, store format 31). Every ledger row the writer appends carries a `chain`
field, `<seq>.<sha256>`: the digest runs over the previous row's digest, this row's seq, and this row's bytes exactly as
the caller wrote them, computed in the store's one writer in WAL order, so concurrent appenders make one chain. The
first write of a build that knows the chain appends a `ledger.chain_started` row (how many rows came before it, and
where they end); after serving, `ledger.history_pinned` adds one digest over all of them. `theseus ledger verify`
recomputes every link, streaming, and exits 1 at the first broken link, naming its position, time and kind and whether
the row was edited, removed or reordered; `theseus ledger head` prints the head (health shows its short form), and
`verify --anchor SEQ:DIGEST` checks the walk against a head recorded earlier (the durability tender stores the head on
each segment's index row). **What it catches:** an edit of a row, a removed row, two rows swapped, a row with its link
stripped, an edit of the history from before the chain, and, against an earlier head, a truncated tail or a chain
rewritten from some row onward. **What it cannot:** a forger who rewrites every later row with Theseus's own code and
has no earlier head to compare against: the chain proves consistency, and a head kept off the machine proves it was not
rebuilt.

```bash
theseus ledger verify          # ledger ok: 1,204,331 rows chained since 2026-10-12 09:14, head 3fa1c09e… (seq …)
theseus ledger head            # the head to record somewhere the store's editor can't reach
theseus-sim crash-test --iterations 40 --restarts 3   # kill -9, tear the tail, verify
theseus-sim bench lifecycle --runs 10 --check         # the §9 budgets: cold start, clean shutdown, kill, swap, restore
theseus-sim bench history                             # each gate's p50 and p95 per phase, with the headroom left
```

(The store's throughput benchmarks behind the numbers above were retired with the engine choice. The lifecycle
bench runs in every gate.)

## The kernel (M2)

Every session has one durable **execution**; every turn is a kernel turn: the execution is woken
by input, admitted under a concurrency ceiling (`[kernel].admission_ceiling`), holds the
per-execution turn lock while it runs, and parks again when the Advancer ends the turn. The
provider call inside a turn is an **action**: `planned → authorized → dispatched` are three WAL
frames committed before the call is made, the budget reservation is taken in the first, and the
response settles it as a `Completion` in the same frame that continues the execution. Every
transition is a ledger row (`action.planned`, `action.dispatched`, `action.succeeded`,
`execution.running`, `execution.waiting`, …).

- **Completions** are one envelope from every source, accepted idempotently: a duplicate is a
  logged no-op, a stray (no matching action) is quarantined and surfaced in `theseus health`, a
  late one after cancel is recorded but revives nothing.
- **The spool** (`<state_dir>/spool`) is where the detached **job wrapper** (`theseusd job-wrapper`,
  its own session via `setsid`, own deadline) writes a result before any delivery attempt, then
  pokes the harness over `spool/notify.sock`. Startup drains it before accepting events; the
  heartbeat reconciler drains it every `heartbeat_secs`.
- **Startup is five idempotent steps** (store, load + requeue interrupted turns, drain spool,
  reconcile, accept); a crash inside any of them is finished by the next startup.
- **Budgets are hard limits** with reservations; unknown usage (an interrupted provider call) is
  held, never released; exhaustion is a terminal state.
- **`/cancel`** is a deterministic control path (`execution.cancel`): it never queues
  behind admission, terminates the execution's wrapper processes by process group, and walks each
  action's cancel lifecycle (`requested → acknowledged → verified | unsupported | uncertain`).

```bash
theseus sessions --state               # one line per execution: state, turns, outstanding, budget
theseus stop ses_…                     # halt what a session is doing; the conversation goes on
theseus health                         # kernel line: accepting, turns held/ceiling, counts by state
theseus ledger -n 20 -k action.succeeded
theseus-sim kernel-sim --seed 1 --seeds 40 --steps 400   # the M2 exit test: seeded fault injection
```

The kernel simulator runs the kernel under a virtual clock with a real store and spool in a temp
dir and injects crashes between any two frames and inside every startup step, lost and duplicate
completions, dropped notifies, jobs that never finish, and cancels; it checks the kernel
invariants after every step and is reproducible from its seed.

## First hands (M3)

A session is a graph of **nodes** in the store (your messages, the model's messages with their
thinking blocks byte for byte, tool calls with the gate's decision, tool results). The model's
context is built afresh each turn by the **view** (`docs/design/view-compile.md`): what the
conversation's place may see, read from the store, frozen for the turn so each loop's request
begins with the bytes of the one before. Each turn's first call is a **compilation** of strategy
`view`, and every loop records it (`context.compiled`). The old way, a transcript kept across
turns and recompiled on triggers or on request, was removed on 2026-11-22 (its compilations
still read).

Native **toollets**, no shell unless asked for: `fs.read`, `fs.write`, `fs.edit`,
`fs.patch`, `fs.glob`, `fs.grep`, `fs.list`, `text.diff`, `git.diff`, `git.log` (native, through
`gix`), and `proc.run` (typed argv; `bash -c` is possible and visible as such). These were M3's eleven. The Daily
Driver added four:
- `http.fetch` and `web.search` (whose text is marked `external`, and classified like any item: Part III Item 259);
  `http.request` (issue 65) sends one HTTPS request with a key from the vault (`docs/design/key-request.md`);
- `task.create`, a background task with its own budget;
- `wake.at`, a reminder that starts a later turn.

The **policy gate**
labels what a call reaches outside `[tools].roots`, always asks before a call given a path of
Theseus's own state (the floor), tells and never asks for a key the owner made available (the 1Password token
file, a broker grant; issue 116), reads no command line, and runs each tool
at its posture (`open`, `notify`, or `approve`); an approval is bound to the exact arguments and
expires after 15 minutes. `proc.run` runs in the detached job wrapper: if it takes
longer than `[tools].proc_sync_secs`, the turn continues without it and the result comes back
later, even across a daemon restart, as a late result the model reads in a continuation turn. Any other call goes on behind its turn
the same way: after that long in a conversation, and within seconds when a message waits (`docs/design/no-call-holds-the-conversation.md`). Since 2026-10-05 `proc.run` also takes `steps`: up to 16 programs run in turn, stopping at the first that
fails, with one result and one approval for the whole batch, judged as its strictest step and run in one sandbox
class; and `fs.patch` recounts a hunk header whose line counts are off (spec Part III Item 175).

The **model catalog** gives every model its context window, output ceiling, and prices, so every
call is priced in dollars (`theseus model catalog`; override or add rows with `[catalog."<model>"]`).

```bash
theseus ask "Run the tests in ~/projects/foo and fix what fails."   # tool activity on stderr
theseus answer                         # what is waiting for you, across sessions
theseus answer act_… approve           # approve, then follow the turn it resumes (decline to decline)
theseus history [session]              # the transcript: messages, calls with gate decisions, results
theseus watch [session]                # follow a session live, whoever drives it
theseus ask -s ses_… "and now?"        # continue a session: its history is the context
theseus tools                          # toollets, policy, calls, shell-fallback ratio
theseus model catalog                        # windows, output limits, prices
```

## Build

```bash
cargo build                                           # dev
scripts/gate.sh                                       # the whole gate: fmt, clippy, the cockpit, nextest, the benches, cargo deny
(cd cockpit && npm ci && npm run build)               # the web UI → crates/theseusd/cockpit/dist (not committed; build it before a release)
scripts/build.sh --profile release                    # an install: the five shipped binaries, locked, reproducible (scripts/RELEASES.md)
scripts/build.sh --target x86_64-unknown-linux-musl   # the portable build: static binaries
scripts/smoke.sh                                      # end to end against the real API
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](../LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
