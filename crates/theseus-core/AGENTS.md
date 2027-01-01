# theseus-core

The agent itself: config and secrets, sessions, the turn, the context compiler, tool calls and the gate, the protocol
server, the push, the outbox, and telemetry. Read by theseusd, theseus-discord, theseus-sim and theseus-exam.

Only what is easy to get wrong and dear stands here. What a module does is in its own doc comment: read the top of a file
before you change it. A subject's depth is in `docs/design/`, indexed in its README.

## Where the big things live

- **The turn**: `turn.rs`, `turn/` (one file a step), `turn/admission.rs` (who waits for a slot), `turn/steer_step.rs` (a message
  into a running turn), `advancer.rs`, `harness.rs`, and `rpc/driver.rs` (continuations, wakes, the heartbeat).
- **The request**: `compiler/view.rs` builds every one (`docs/design/view-compile.md`); `compiler/layers.rs`, `compiler/clearing.rs`,
  `turn/view_step/`, `context_files.rs`, `project_context/`, `catalog.rs` (each model's window, prices, caching).
- **Tool calls**: `toolrun.rs`, `toolrun/`. The gate's order is `toolrun/order.rs`; its postures `policy.rs`; the floor
  `toolrun/guarded.rs`; secrets to a job `broker.rs`; `sandbox.rs`, `egress.rs`, `cancel.rs`, `term/`. Deferral: `tools_defer/`.
- **The protocol server**: `rpc/` (`server.rs` routes by name), `bus.rs`, `outbound.rs`, `rpc/ordered.rs`.
- **Facts**: `fact/`, one type a thing that happened. The ledger's kinds: `crates/theseus-protocol/src/ledger.rs`.
- **The push and the work board**: `push/board.rs`, `push/work.rs`, `push/work/`. **How the work stands**: `work_now.rs`, its one
  text; a task is in flight by `WorkView::in_flight` and nothing else. **What waits for the owner**: `needs_rows.rs`.
- **What he holds**: `rpc/hold.rs` over `rpc/task_pause.rs`.
- **Questions**: `rpc/answer.rs`, `ask.rs`, `needs_you.rs`; **what he says in chat**: `chat_acts.rs`.
- **Tasks**: `task.rs`, `task_graph/`, `arrangement.rs`, `check.rs`, `task_lineage.rs`, `project/`. **Time**: `wake_home.rs`,
  `routine.rs`, `watch/`, `commitments.rs`.
- **Jev**: `judge/`, `routing.rs`, `job_model.rs`, `engage.rs`; the packs are theseus-judge's. **Labels**: `content.rs`, `item_labels.rs`.
- **Memory**: `recall.rs`, `recall/`, `turn/recall_step.rs`, `history_tool.rs`, `tender.rs`, `import/`, `retract.rs`.
- **Who**: `personas/`, `card/`, `initiative/`, `places.rs`, `owner_words.rs`, `peer_proc.rs`, `ontology.rs`.
- **Landing**: `landing/` (`work.land`, `docs/design/landing.md`). **Where each change stands**: `changes/`.
- **Outside**: `mcp/`, `extend/`, `flow/`, `lsp/`, `aws/`, `google/`, `provider/`, `web/`.
- **Money**: `turn/budget_step.rs`, `day_ceiling.rs`, `rpc/budgets.rs`. **Exits and secrets**: `scrub.rs`, `exits.rs`, `secrets.rs`.
- **Start and stop**: `config.rs`, `config/`, `config_copy.rs`, `startup.rs`, `crash.rs`, `restore.rs`, `sweep.rs`.

## The turn and its frames

- **A plain turn writes 4 frames, a loop with an in-process tool 4 more.** Each frame is a disk sync a person waits for. An
  observability row rides in the turn's next frame, the session's write in `end_turn`'s: never open a frame for either.
- **A turn has one exit after it begins**: `turn_body`'s error goes to `fault`, which closes the books. An error returned by
  another path leaves paid loops unbooked.
- **Every `tool_use` gets a result, whoever ends its execution**, or the provider refuses the next request.
  `answer_after_cancel` writes what a cancel left. A call that may have run is `unknown`, never "not run".
- **A late completion after a cancel drops the node that rode with it** (`accept_completion_with` writes `extra` only for a
  settle): the turn that holds the result writes it.
- **The take frame keeps what its retry needs.** Where a wake's or report's reply goes is a META record written in the taking
  frame: a field in memory is gone after a crash, and the reply with it.
- **A deadline, a steer and a queued submit belong to the turn they started**, keyed by session and arrival. Keyed by session
  alone, a later message takes an earlier turn's.
- **A model's own wait in the turn must yield to a person** (`toolrun/waits/steer.rs`): a new wait that does not hear the steer
  keeps the owner waiting for a job.
- **A cut stream is settled at an estimate, never held unknown**, and a stop that lands after the stream ended keeps the answer
  and runs none of its calls.
- **Where work runs**: an in-process toollet on the CPU pool (`cpu.rs`), a network wait as `Backend::Async`, a verb over Theseus's
  own state as `Backend::Harness`. A disk wait goes through `theseus_store::blocking`.

## Locks and state

- **Lock order**: the session's, then a task's, then an execution's; a session's lock goes around a kernel transaction, never
  inside. The locks belong to an OS thread, so nothing holds one across an `.await`.
- **Kernel writes made together are one `Kernel::frame`**, with the core's records added by `stage`.
- **A write that takes the session's lock runs after the frame that wrote the node, never inside it**: the lock is not
  re-entrant, so the turn would wait for itself.
- **A static, a detached thread, or anything kept in `Core` holds the core and the store by `Weak`.** One `Arc<Core>` kept the
  store open past a clean stop, and every later start paid for redb's repair.
- **Every child process goes through `theseus_kernel::children::spawn`**, or the reaper takes its exit status (`ECHILD`).
- **Read by the store's terms, never every record**, on any path that runs often: the start, a tick, health, a turn. The
  owner's store has tens of thousands of sessions.
- **A walk over a transcript reads stub fields** (`n.kind`, `n.id`, `n.origin`) and touches `n.body` only for the nodes it needs:
  a closure typed `|n: &Node|` over stubs decodes the whole session. Type it `&Stub`.
- **No new timer.** What is due hangs on the harness's tick, a deadline or a `Notify`; an idle daemon writes no frame.
- **Old records still decode, and nothing writes them again.** Before you delete a type, look for it in old stores
  (`tests_layouts.rs`, `LedgerKind::RENAMED`).

## The request and its cache

- **Nothing of one request or one session goes in the three shared layers** (`header`, `persona`, `project`): one changed byte
  there costs every session its cache. What is the session's goes in the session block, what is the turn's at the tail.
- **The view is frozen within a turn.** Context files, memberships and loaded tools change at the next turn's first call; a
  change mid-turn breaks the cache and the preserved thinking.
- **Thinking goes back only to the provider that wrote it, and only within a turn.**
- **A recalled note's header, a file's rendering and a stub keep their bytes once written**: compute them at the write, never
  again at a render.
- **Change `render::State::item`, never a copy of it**, and never derive the sent messages from the spec: both end in two
  histories that differ by a byte.
- **A set of tools is a new `Tools`, never changed in place.** It is an `Arc` with its digest; a `Vec` of 100 KB cloned a dozen
  times cost a person 25 ms a turn.
- **A block the harness writes says whose it is**, by `content::CONTEXT_NOT_THE_OWNERS` or `content::NOT_FOR_THE_PERSON`. Never
  retype either: a model that takes the harness's words for the owner's acts on them.
- **Price a usage through `terms`, `reserve_micros` and `reserve_parts`**, never a row's base prices: a model may have a second tier.
- **A call that must answer through one tool** uses `provider::one_tool::one_tool`, and asks with thinking off where
  `Catalog::forcing` lets it: thinking spent a small cap and half a sentence went out.
- **A new tool goes in a family** (`tools_defer/family.rs`), in the template's `[policy.tools]`, and costs tokens in every
  request that loads it: a deferred family unless every turn needs it.
- **A place kind's committed defaults never name a benchmark or a harness.**

## Places, and whose word it is

- **A place's class decides tools and publishing, never context.** Nothing is withheld from a model request because of who is
  present, where it is, or a label. Do not build a filter of context by place again: the owner took it out.
- **A shared place gets the public tools alone** (`places::public_tool`), file tools only under `[places] public_paths`. A task
  takes its parent's class, a class that cannot be read is shared, and it is fixed for the turn.
- **Approvals, trusts, undos, publishes and every owner's verb go through `judge_act`**: the owner, from a private place.
  A second check written by hand misses the agents that run as his user.
- **An agent's process is not the owner**, though it owns the same socket: `peer_proc.rs` says which, and money and AWS are the
  owner's alone. A new verb of his joins `client::OPERATORS` too, so a job's shell is refused.
- **No chat act is reached by matching his words.** It is a tool, a button or a command: matched words acted on what he only
  mentioned. `owner_words.rs` says whose words they are, never what they want.
- **Jev and the night write no persona, no rule of his and no person's membership**: those are proposals he answers.
- **A virtual place (`thread:…`) is private and posts nowhere.** Threads are not containers: nothing routes to one.

## The gate

- **The gate never refuses and never parses what a command does.** What a place is not offered is refused before it. The order
  after that is written once, in `toolrun/order.rs`, which `policy.explain` runs too: never copy it.
- **The floor is two kinds**: a secret asks for every access but a search; Theseus's own text asks for a write, and a read is
  told. Whatever hides the floor (L1's view, the mask, tool walks, language servers, imports) hides both kinds.
- **A tool's plan names every path and argv it will touch**: the gate reads intent from nothing else.
- **A server's or an extension's own hints never loosen** its tools; only the config's words do.
- **An L1 call runs at notify, and nothing falls back from L1 to L0.** The owner's own word about the tool still asks.
- **The AWS keys and the providers' keys never reach a job** but by a `[broker]` grant; an `aws_account` grant is a short session.
- **A granted tool of a routine is its own run's alone**: a task the run starts has no grant, and the floor still asks.
- **A question's words come from `rpc::offer` and the protocol**, its answers from `answer_options`: a surface that words its own
  asks something else than what is done.
- **`owner_ask` is a question, not an approval**: a plain yes is refused, since it chooses nothing.

## Secrets, results and labels

- **The stored record is raw; the copies that leave are not.** `scrub::Substitution` is the one pass, at the exits
  (`exits.rs`). A text sent by another road than the courier's `Lane::write` passes `core.exits.text` first.
- **A question, a preview and a digest are exits** too.
- **No value in a log, an error or a health line**: name the secret.
- **Results tell the truth**: `toolrun::cap` cuts on line edges and says how to get the rest. A listing names its scope.
- **A label is one item's, never a conversation's**, and nothing is held or refused for it. What is private is Jev's to judge:
  no list of words or paths decides it. `[privacy] sensitive_names` is the owner's own list.
- **Outside text is a reader's input**: a new reader joins `tests_outside_text.rs`, since the release aborts on a panic.
- **Text from outside never proposes a rule, a fact about the owner or an act as his**: evidence is the operator's text alone.

## Money

- **Limits notify, they do not restrict**: past a limit the call goes out and he is told once. What still asks or stops: a
  pinned limit, AWS, and the hard multiple. Do not add a refusal for tokens.
- **Every paid call is reserved and booked to the day's ceiling**, a background one too; a new kind of spend joins
  `day_ceiling::SPEND_KINDS`, or the day's sum is wrong after a restart.
- **A reset never frees held money**: a call over `Budget::available_after_reset` fails the turn, and asking again loops.
- **A call that may have run keeps its money held or booked**, never released.
- **A bulk run over his history is his press each time**, with what goes out and what it may cost said first.

## Jev

- **Every judgment decides something, or is not asked** (`WIRED`). A measured run is `Mode::Measured`, and nothing acts on it.
- **The gate's decision never waits on Jev**, and no turn waits past its limit: no answer, a late one and an unreachable Jev go on
  as if not asked. A late verdict is the next message's.
- **The sink's frames are written between turns**, never inside one, and nothing of a judgment rides in a turn's frame but its mark.
- **A model the owner named is a pin**: routing moves neither it nor its effort. Jev picks only where nothing is named, at a
  job too (`job_model.rs`). **The one site that is not Jev's** is the dream's guidance: a named exception, not a gap.
- **The router names no GPT model, and no rule is built on a model's country of origin**: the owner took the last one out.
- **A turn fixes its model once**: a change lands at its next turn, never mid-call.
- **A new pack version** is measured first, then named everywhere the old one stands (`crates/theseus-judge/AGENTS.md`).

## Memory

- **Recall never holds a turn past `[memory] recall_deadline_ms`**, and a recall's note is references, never copies.
- **Recall reads no English from the message**: no named time, no "now". A time is the model's to ask, through `context.history`.
- **A boost and a rerank reorder; they admit nothing** a filter dropped.
- **A handle the turn was not given is text, never a citation**: a model can make one up.
- **An imported session never takes a turn** (`import::refusal`), and a list leaves it out unread: a walk that visits them pays
  for tens of thousands.
- **A wrong fact is retracted by `fact.retract`**, which follows it everywhere it went. Deleting a node leaves the copies.
- **His instruction file is his**: what Theseus proposes for it is a card (`config_change/prompt_file/`), never a write.

## Tasks, wakes and questions

- **How work stands is read from the records** (`work_now.rs`, `changes/`), never from a report or a memory of it: a task said
  "done" while its branch had not landed.
- **Whatever starts work by itself, or tells him of it, asks `TurnRunner::task_paused` and `Kernel::held_since` first**: what he
  stopped must stay stopped.
- **What waits for him is one list** (`needs_rows.rs`): a surface that counts for itself shows another number.
- **A task change names the `version` it read**, under `Store::lock_task`. Objective, acceptance and abandoning are his to approve.
- **A task's arrangement quotes the parent's transcript**: a brief of Theseus's own words alone loses what was asked.
- **A check task never sees the checked session's nodes but the report**, or it repeats the claim.
- **A future thing is a wake with a purpose**, under the kernel's caps and its one due scan: no second scheduler.
- **Who sets a wake hours out takes it back when another comes first** (`wake::drop_look`): it holds the end of every later turn.
- **A time a person typed is read by `wake_when.rs`, in the daemon's zone**: a second parser means another hour.
- **No message of his is lost to a running turn, a restart or an unbound place**: a new road for input goes through
  `turn.submit`.
- **Every unasked message to him opens with `owner_note::head`** (kind and title), from `docs/messages.md`. The DM task flow is
  locked, and does not.
- **A message the daemon starts in words has a template to fall back to**, and a cut-off answer is never posted.

## Surfaces

- **One fact, recorded once** (`TurnCtx::record`, `Core::rec`): a row, notification or sentence written by hand at a site
  drifts from its record.
- **A new protocol method** gets its arm in `rpc/server.rs`, its class in `mcp_server.rs` (`ALLOWED`, `JUDGED` or `NOT_FOR_MCP`), and a
  place in `rpc/ordered.rs` when it changes a session: two calls on one session otherwise race.
- **A surface that reads no private text** (`Surface::reads_private`) gets ids, sizes and sources, no words: Discord's binding, the
  MCP server, and a connection no listener named.
- **A read for a surface runs on the blocking pool and writes no frame.** Nothing on a turn's path waits for it.
- **The board is a projection of frames, written nowhere.** Work out nothing in a surface that a `WorkView` says.
- **A gauge or a health line reads what is held in memory**: the cockpit asks for health every two seconds.

## Jobs, terminals and the outside

- **A job is stopped by `ToolRuntime::terminate_all`**, whole tree, and its verdict says how it knows. Only its session may
  name it.
- **A command that never started says why**, never "(no output)".
- **No MCP server, tender, language server or keeper starts before serving**, and a stop sends SIGTERM and never waits.
- **An MCP tool is `NonRepeatable` and its result outside text** unless the config says otherwise; after a timeout its outcome
  is unknown.
- **An extension runs from its frozen copy**, by digest, in L1. What he acked is those bytes.
- **Never send a language server a checkout's path, nor a build script's, manifest's or proc-macro crate's text** (it runs them),
  and put a document back with `Client::release`: rust-analyzer drops a closed file.
- **Anything that asks a language server outside an `Asked` takes the gate too** (`Board::hold`): another checkout's files may be
  laid over it.
- **A hand in AWS is settled by its envelope's HMAC**; one that fails is quarantined, never taken.

## Config, start and stop

- **The template is the contract**: change a default in `config/theseus.example.toml` too. It is public: no deployment's values.
- **A key that goes joins `config/retired_keys.rs`, a renamed one `config/renamed.rs`.** An unknown key stops the daemon at its
  start, and the owner's config is older than your change.
- **Serve first.** What is new at a start goes after serving: secrets resolve behind the socket, and each consumer waits alone.
- **A stop right after serving must find nothing holding the store**: start a background thread a moment later, holding `Weak`.
- **A feature that needs a key says so** through `config/needs.rs` and health, and is never silently off.

## Tests

- Run `cargo nextest run --workspace -E 'package(theseus-core)'`, never `cargo test -p`: it builds every dependency twice. The crate
  does not fit in the memory of a small machine.
- `tests_registry.rs` is the reader rule, `tests_layouts.rs` the store's version rule, `tests_output.rs` the output golden
  (`THESEUS_GOLDEN=write` rewrites it; the diff is the review).
- `FakeProvider::scripted` and `Parts::for_tests` build a core; `Core::build_with_clock` runs it on a `VirtualClock`.
- A test of the hour or the local day starts with `test_support::pin_mid_period()`: gates run through midnight.
- A temp directory comes from `crate::scratch`: one leaked into a task is otherwise never removed.
- `test_support::until_event` waits by name, so a hang says what it waits for.
- A test that names a `[landing]` repo and runs the driver sets `landing.improve = false`, or the look at his own work starts in it.
- A test that counts Jev's calls or frames sets `memory.mode = Off`, and no test daemon turns the judge on.
- A core test with an inline launcher must not kill a job: its "wrapper pid" is the test process.

## Traps

- A vendor may serve its own model under another's id, and a floating alias changes under the same id: read the served model.
- `/stop` is not a cancel: it halts the work and keeps the conversation.
- A debug build asserts that a turn's kept transcript equals the store: a node written past the turn's handle panics it.
- A mark kept by the clock is bounded by the newest record read: a clock that once read ahead would skip what came after.
