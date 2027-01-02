# The Ship of Theseus, chapter 2: Part I, §0 to §2, the thesis, settled decisions, and principles ([index](README.md))
# Part I — Specification

## 0. Thesis

Theseus is a **durable agent runtime with a provenance-aware context compiler**: work has an identity, authority has a boundary, actions have recoverable histories, and context is compiled from one logical history with a manifest, appended to by default and recompiled only when something real demands it. Concretely, it is a single statically linked Rust binary that runs thousands of concurrent conversations, talks to humans through Discord in text and voice, acts on the world through AWS-native tools and graded shells, and owns its own turn loop against the Anthropic Messages API. The loop does not stop on a counter; it stops when Jev judges that the work has reached a definable stopping point, and otherwise keeps going. Context is one multi-rooted, typed-edge graph held in memory, from which every prompt is assembled fresh. Tasks, memory, judgments, and self-tuning are intrinsic to the runtime. Every capability is a plugin against a small core, but the shipped binary is opinionated: Discord, AWS, Anthropic, and Jev are always present, and MCP is a first-class capability in both client and server roles.

It runs on one large node. That node may be an EC2 instance or the owner's desktop. "AWS native" means the AWS tool surface is deep and default, not that the harness must live in AWS.

## 1. Settled decisions

| Topic | Decision |
|---|---|
| Language, artifact | Rust. One statically linked binary per target. No dynamic linking, no sidecars; helper processes are the same binary launched with a role flag. _As built (2026-10-02; §3.18): CI builds static musl binaries, and the install builds for the host's glibc, so the installed binaries are dynamically linked. ~~Lane bench2's reproducible builds (theseus-goa8) may settle which the install uses.~~ Settled by measuring both (theseus-goa8, Part III Item 48): musl uses 16 to 25 % less memory and stops and starts 20 to 40 % quicker, but its allocator costs allocation-heavy work 36 % more user CPU, so the install stays glibc, built as `release-thin` by `scripts/build.sh`. Two builds of one commit are byte-identical._ _(2026-10-06, theseus-u8ig; Part III Item 195: CI no longer builds the musl target (since theseus-o8nk its workflow runs only what passes on a stock runner: formatting, clippy for the host, the cockpit and cargo-deny), and main's static build had stopped compiling, unseen, until smalls fixed a `libc::sched_param` literal (musl's struct has four more fields) and a deprecated `time_t`. The static pair then built: `theseus` 5.9 MB and `theseusd` 59.4 MB, both static-pie. A musl `cargo check --target x86_64-unknown-linux-musl -p theseus-core` catches such libc differences.)_ |
| Licence | Open source, **dual-licensed MIT OR Apache-2.0** in the Rust convention (decided 2026-09-25): Apache's patent grant and contribution clause for those who want them, MIT's brevity for those who do not. Permissive-only dependencies enforced by `cargo deny` from the first commit. No AGPL (rules out linking Vestige). _As built (Review 2's consideration 5, 2026-10-01; Part III Item 44): MPL-2.0 is off `deny.toml`'s general list, and `shellexpand`, which brought it in through `option-ext`, is replaced by a few lines that expand `~` and `$NAME`. The seven MPL-2.0 crates that the voice engine's songbird brings (symphonia's four, hpke-rs's three) are allowed by name, ~~pending the owner's decision (theseus-yl5w)~~ by the owner's decision of 2026-10-03 at 15:26 (theseus-yl5w), so voice rejoined the build (Part III Item 83)._ |
| Comms | Discord only, text and voice. One Discord application invited to many guilds. |
| Model path | Direct Anthropic Messages API. Bedrock is a possible later provider, not the default. _Since 2026-10-04: route.v1 picks the model for each message by its interaction mode, live (the owner, 09:51 and 18:02; Part III Item 139), from the operator's routing table (23:12); and a request the model refuses is retried once on its fallback, Sonnet 5 for Sonnet 5.5, and says so (22:32; Item 154)._ |
| Hands | AWS tool surface is deep and default. Shells are graded: local host, local native sandbox, and AWS classes, chosen per job by Jev within policy. **L0 (native host shell) is the default** for the operator's work deployment; agent-authored code and package installs go to L1; the open-source distribution ships L1 as default with L0 as documented opt-in. Committed 2026-09-24, to be revisited on evidence. _Decided 2026-10-06 (the owner, 14:21 to 22:33; §2): the AWS surface becomes a tree over `aws.call`, incrementally discoverable: typed tools for the services that cover 90% of the observed use, each operation's first sentence in the catalog, leaves declared and deferred, BM25 tool search, and Jev's branches loading a branch of the tree at the inbound point, on by default and measured in use (theseus-0nnk, to build)._ |
| Home AWS account | **Theseus owns it** (the owner, 2026-09-30). Theseus is the complete, virtual owner of its home AWS account, not a limited user. It may mint IAM roles and session policies to narrow its own hands, as it sees fit, and every call is attributed to its execution. The operator's only hard limits are the budget (so experiments can't run up the bill) and a SOC2 security stance: no public-IP ingress, everything as infrastructure as code, and the operator's company's AWS standards. Where those limits are enforced, so that the account's owner can't remove them, is open (theseus-mgw). The budget (the owner, 2026-10-01) is **$50 a month, $5 a day, and $1 an hour**, a cascade of tripwires:

- the month is an AWS Budget whose stop at 100 % attaches `theseus-deny-spend`;
- the day is an AWS Budget that alerts;
- the hour is metered by Theseus itself, since AWS's billing lags by hours: each AWS action's estimated cost is
  reserved before it runs.

_As built (2026-10-03, C2; Part III Item 78): the owner gave the go-ahead for the first writes at 11:24, with a cap under $1 a month on what the stacks themselves cost, and the stacks are lean, about ten cents a month: SSE-S3 rather than customer keys, and the CIS checks as EventBridge rules rather than alarms (§3.25). The month is built: a $50 AWS Budget whose stop at 100 % attaches `theseus-deny-spend`, reconciled from the config and read every six hours. The day's and the hour's tripwires are not built yet; they come with the hands' reservations (row 40). The owner cleared the bootstrap that makes the stacks at 14:20, lean, ~~and it runs after this record~~ and it ran that afternoon: the three stacks were up at 14:54 and their guards set at 16:34, and the account signs with role sessions since 17:15 (Item 79). Where the limits are enforced (theseus-mgw) he answered then too: no SCPs yet, "for now, budgets and notify are fine -- visibility first"._ _At 17:22 he chose that the $50 budget counts the whole account, its other services included (theseus-mhvb)._ _Since 2026-10-04 the hour's and the day's lines are built, with the hands' reservations (Part III Item 116), as alerts that are the authority: "let the budget notify be the authority unless 'runaway train' mode is triggered, which is, observationally spend is 10x over the limit" (the owner, 11:26). At ten times a line, new AWS actions are refused, with words, until the hour or the day turns or the owner raises the line; running hands finish (Item 147). At 18:07 he chose both triggers, a call's reserved worst case and the spend observed: "defense in depth -- both methods". The rule is AWS's alone; Jev's day budget is separate ("AWS <> model budget", 12:45)._ _Since 2026-10-06 (the owner, 19:05; §2): Theseus's AWS tools bind this home account only. Work in any other account, when the machine is logged into one, goes through the aws CLI in a shell, under the shell's own gates, never through the AWS tools._ |
| Execution model | **Event-driven.** No in-flight state lives only in harness memory; every dispatched thing is a WAL record with a harness-minted correlation id; completion arrives as an event (in-process, Unix socket spool, SQS pull, loopback HTTP as the off-by-default exception); the harness is quiescent between events; the one-minute heartbeat is the level-triggered reconciler. Adopted 2026-09-24 from the owner's all-webhook proposal, with "webhook" generalized to "completion event" and "unkillable" replaced by "detached, durable, cancellable" (§3.3, §3.16). |
| Deployment | One large node: Theseus, source trees, and sandboxes together. Must also run on a home desktop with every AWS dependency optional at runtime. _Linux only, by design (the owner, 2026-10-04 13:10): Theseus uses what the kernel offers, file watching, light processes and cheap spawning, rather than the least common denominator (Part III Items 149, 151 and 152)._ |
| Durability | Local fsync to a persistent SSD is the floor, before any action is dispatched. Off-node durability is **eventual, 5–60 s** (measured, not asserted), produced by asynchronous durability work the core performs in the time a turn has surrendered to a remote (model call, shell, judge, human). Single node; no replication. _On the owner's daemon since 2026-10-06 (his "Yes" of 2026-10-05 at 17:35; install #6; Part III Item 198): the tender ships the WAL's tails and the blobs to his own bucket. Its first pass shipped the whole store, 5.3 MB (the WAL's 5.0 MB and 207 blobs), within 44 s of the restart, and health read it caught up at position 5,732; a restore drill from the bucket gave back the same 6 sessions and 332 nodes, with the same ids._ |
| Storage kernel | **Decided by measurement (M1, 2026-09-26): the WAL is the truth; a pure-Rust embedded store is a rebuildable index over it, and that store is `redb`.** On identical fsync-bound workloads the two candidates append at the same rate (the disk decides); with fsync removed `fjall` appends 1.7× faster but `redb` reopens 2× faster and answers "latest of every key" 10–17× faster, is one file, and has no background compaction. _(Amended 2026-09-29, theseus-0g4: `fjall` and the `Index` trait were removed in batch C. The index is `redb`, and a store manifest or a config naming any other engine is refused.)_ |
| Unit of concurrency | **One turn per session.** A session is a task or a conversation; each has exactly one execution and one turn lock. Thousands of sessions exist durably; those with runnable work run concurrently, bounded by an admission scheduler; the rest are parked at zero cost. Channels order deliveries, not work. (the owner, 2026-09-25.) |
| Graph shape | The context graph is a **DAG with multiple parents**, not a tree. A node belongs to a channel, to a session, to any number of compilations, and to derived nodes at once, each by its own typed edge. Order within any lineage comes from the node's WAL position, never from a single `next` chain. |
| Session persistence | A session persists as a small record pointing at its current `Compilation` and its tail range; it is durable by reference and resolves to a lineage of compilations linked by `derived_from`. Nothing is copied per session; rendered prefixes are a rebuildable cache. |
| Secrets | **All secrets live in 1Password**, in the deployment's vault, read at startup through a service account. The only secret the process may receive any other way is the service-account token itself. Config references secrets as `op://vault/item/field`; no secret value is ever written to disk, config, log, or ledger. _Since 2026-10-03 (the owner's D6; Part III Item 93): a `[secrets]` entry may also be `env:NAME` or `file:PATH`, for containers, CI, and anyone without 1Password; the vault stays the recommended source, and `theseusd check` and health name every secret that comes from outside it._ _Since 2026-10-04 (the owner, 13:05; Part III Item 138): the operator's config is a file on the machine, `/etc/theseus/theseus.toml`, which `theseusd` looks for by default, and no longer a vault note. It holds no secret: its `[secrets]` stay references into the vault._ |
| Wire protocol | The core is a server speaking **JSON-RPC 2.0 over newline-delimited JSON**, on stdio when spawned and on a Unix domain socket as a daemon. Every client, including the in-binary CLI and later Discord and the web UI, talks to the core only through this protocol. |
| Loop, turn | A **loop** is one pass through the toolchain manager to the provider and back. A **turn** is the sequence of loops run under one acquisition of a session's turn lock, ended by the Advancer. |
| Recompilation | A session's compiled context is **appended to by default** and **recompiled only on need**. Deterministic triggers (audience, policy, schema, window) force it; otherwise Jev judges whether a real-world change warrants it. Long single threads therefore evolve exactly like a plain transcript, and cache their prefix. (the owner, 2026-09-25.) |
| Repository | `~/projects/theseus`, `github.com/zeroaltitude/theseus`. Its root `AGENTS.md`, which `CLAUDE.md` imports, is the guide for any agent that programs it, with a guide in each directory that has rules of its own (theseus-7gkd; Part III Item 40). _Since 2026-10-06 (the owner, 12:55 and 13:31; §2): the public tree names no person. The owner is "the owner", or `zeroaltitude` where an account is meant; the assistant is Tabitha/Claude; anyone else is a collaborator. The names lane cleared the tree and the spec's master (Part III Item 217); history is not rewritten._ |
| Turn lock | Per execution, exactly one turn advances at a time (the "GIL"). The lock is held only during local work and released at every offload boundary; the freed time is spent on durability, indexing, and maintenance. |
| Shell default | L0 **and** L1 both ship in the first useful agent. L0 is the early operator default, explicitly subject to change once L1 has real mileage. _As built (2026-10-02, step 17b; Part III Item 58): `proc.run` runs in L1 when the model asks (`sandbox: true`), or when `[sandbox] l1_argv` or `default = "l1"` says so, and the default stays `l0`. An L1 job runs at `notify` unless the operator's own `[policy.tools]` line for `proc.run`, or a "should have asked", asks for approval (the owner, 2026-10-02 at 09:39 and 16:03; Item 59)._ |
| Control-plane separation | Running the runtime and its storage under a separate OS identity from L0 jobs is an option, **strongly recommended** in the documentation and the installer, not a default. |
| Agents | One agent, many roles. No multi-agent, no inter-agent conversations. |
| Conversations | A conversation is the subset of the node graph that happened on a particular channel, in temporal order. Nothing more: it is a derived view, not a stored object, and it never ends because a channel never stops accumulating nodes. Many participants. Each **execution** (§3.15) acts in exactly one channel at a time; many executions run concurrently across channels. |
| Tasks | Fluid and conversational. The agent sees the whole task graph and reshapes it with the operator or alone. |
| Memory | Not a separate store. The graph is **append-only, always**: compaction *adds* summary nodes and later views may not include what was trimmed, but no node is ever lost. "Memory" is any node that retains enough strength to be selected into a prompt; decay lowers selection weight and moves payload to cold storage, it never removes anything. Implemented natively behind a `MemoryScience` trait; Vestige not used. _Reaffirmed 2026-10-06 (the owner, 09:16; §2): Theseus's own memory is strictly preferred to a live link to Vestige, which the move of his earlier agent's memories had prepared as an MCP server, and which was dropped. What M6 lifted from it as prior art stands: FSRS-6 from the published algorithm, activation's decay of 0.7 per hop, a near-duplicate's cosine of 0.92, and store gating done natively (M6's design, §1)._ _Since 2026-10-06 (install #8, 17:26 to 17:28; §2): the owner's prior assistant history is in his store, 21,779 episodes imported whole, each labelled with its provenance, in 2 min 4 s with none rejected (Part III Items 201 and 219)._ |
| MCP | Full mode: Theseus is both client and server. Prompts and elicitation in; sampling in, budgeted and Jev-judged. |
| Proactivity | The agent may open a conversation with a human unprompted. Safety rests on the Jev security classifier plus a default-safe operator environment. |
| Destructive confirm | Goes to the person who issued the request, as an **approval dialogue in a trusted channel**. A trusted channel is any surface the static config lists as trusted (a Discord channel or DM, the web UI, the CLI), provided every member is a trusted user, also listed in static config (the owner, 2026-09-27; §3.9). When there is no requester (proactive or scheduled work), it goes to the **owner**. Timeout means no action. _As built (2026-09-29, theseus-sgh; §3.9 "Approval"): without an `[approval]` section any surface answers, as before. With one, the CLI and the web UI are trusted channels when listed, since their member is this machine's operator. A Discord card for a place that is not a trusted channel goes to the requester's DM when that DM is trusted, else to another trusted user's DM, and the place gets a note. When nothing qualifies, the place gets the note alone._ _Built 2026-10-01 in lane hardening2 (Review 2's consideration 2; Part III Item 44): without an `[approval]` section only the owner answers, through the CLI or a Discord DM the bindings file binds. The web UI and a guild channel answer once the section names them, and health says `approval: open` while anything beyond the CLI and the owner's DM may answer. A section that lists no channels means the CLI and a trusted user's DM._ _Since 2026-10-03 (Tier 7.6; Part III Item 85): `[approval]` is retired. An answer counts only from a private place (the CLI, the web UI, a DM with the owner, or a channel bound private), and only by the owner (`[places] owner`, else the person of each DM the bindings file binds); a shared place's cards go to the owner's DM._ |
| Owner vs operators | One **owner** per deployment: whoever runs the Theseus runtime, whether that is zeroaltitude, a company's CTO, or a single person on their own laptop. The owner holds final authority over policy, budgets, and unrequested destructive actions. Many **operators** may converse with and configure the system within what the owner allows. |
| Owner's property | There is never a proposed action the owner cannot give an overriding approval for when it concerns the owner's own property (a repository, computer, or instance the owner owns), so long as it is in concordance with the model's terms of use and safety policy (the owner, 2026-09-27). Property is declared statically in config. The override is owner-only and given in a trusted channel, and the floor takes a stronger ceremony (§3.9). _Since 2026-09-28 the gate refuses nothing, so the principle holds by construction: the owner can approve anything that waits, and the floor's ceremony is moot (§3.9; Part III A3b)._ |
| Gate | **Notify over block** (the owner, 2026-09-28). Every tool and every MCP inherits one posture, `open`, `notify`, or `approve`, with per-tool and per-MCP overrides. The gate never refuses a call, and the floor always asks for a secret and for a write of Theseus's own text; a read of that text takes the posture and is told (§3.9; issue 146, 2026-12-21), and a search (`fs.grep`, `fs.glob`, `fs.list`) is told wherever it looks, a secret included (issue 151, 2026-12-21). |
| Unprompted actions | All allowed without confirm: DM a human, open a thread, post in a channel, speak in voice. The agent must be invited to a channel first, voice or text; it never joins uninvited. |
| Task terminal/stalled states | Judged by Jev like every other loop state; escalated to a human only when Jev's confidence is in question. No separate verification tier. Deterministic control paths (`/stop`, revocation, budget exhaustion) bypass Jev entirely (§3.15). |
| Provider outage | Fail closed and say so in Discord. No secondary provider. |
| Voice mode | PTT vs VAD is a human Discord preference, not an agent concern. |
| MCP server auth | Deferred; a single static API key for now. |
| Budgets | A first-class, flexible notion attachable to parts of the system by design; semantics deliberately unspecified for now. _Since 2026-09-29 the first budget is built: dollars, a $100 limit per session, and a reset the operator approves at the limit (the owner; §3.13)._ |
| Reachability | Localhost only, outbound OK, no inbound. External proxies handle exposure. _Since 2027-01 one exception (issue 374), by the owner's decision of 2026-10-09: where `[server] listen` names an address, other Theseus servers may reach this one there, over TLS 1.3 in which both prove their identity. Unset, nothing listens._ |
| Encryption at rest | Required, provided by the platform (EBS volume encryption, LUKS on desktop), not by Theseus. |
| Roles | Hints to the model, never enforced policy. Policy lives in §3.9 only. Upgradable later if it fails. |
| Redaction | Append-only is the logical history model. **Payload erasure is an allowed, receipted exception** for secrets and other must-not-exist content, with lineage-aware invalidation (§5.6). Suppression alone is not sufficient. |
| Deferred | GDPR/right-to-be-forgotten, MCP token scopes (one static key = one shared principal under the binding ceiling, accepted for now). Backup *restore path* is not deferred (§6); backup *drills* remain deferred. |
| Policy administration | The operator administers the Discord-role-to-policy mapping. |
| Observability | CloudWatch for historical search. An in-binary web UI, in the spirit of the OpenClaw gateway UI, for immediate and local: conversation snooping, RL feedback, category management and scoring nudges. _Since 2026-10-06 (the owner, 13:50 and 22:37 to 22:51; §2): the cockpit is rethought, its phase 2 built in parallel lanes under a standing rule that no datum the old cockpit showed is lost, moved being fine and gone not, held by an inventory of every datum and its new home (Part III Items 238, 239, 242 and 243)._ |
| Embeddings | Local Nomic Embed v1.5 in the index tender, shared by all nodes, model id stamped on every vector. |
| Name | Theseus. |

## 2. Principles as constraints

| Principle | Constraint it imposes |
|---|---|
| FAST | Speed is a goal, not a tiebreaker. Every lifecycle edge has a budget in §9: cold start, clean shutdown, crash recovery, binary upgrade, migration, restore. The simulator measures each one on every commit, and missing a budget fails the gate the way a failing test does. Serving comes first. Nothing on the path to answering the socket waits on the network, a model, an index rebuild, or work that grows with history. Secrets, credential checks, warm-up, and integrity verification finish after the socket answers, and a request that needs one of them waits for that one alone. A migration never runs before serving: a release reads every format its supported predecessors wrote, and a tender rewrites old data afterwards. Shutdown never waits on work in flight, because in-flight work is already a durable record. A backup is a snapshot, never a copy on the start path. Between two otherwise equal designs, take the faster; when the faster one costs complexity, measure before refusing it. (the owner, 2026-09-27, after an OpenClaw restart spent about six of its seven minutes before serving copying, integrity-checking, and migrating 9 GB of databases, one after another.) |
| EFFICIENT | An idle conversation costs kilobytes. Ten thousand on one node is the target; hundreds already beats everything but a hyperscaler's managed agents at a fraction of the cost. |
| TASKS | A persisted task graph, read whole every turn, edited through structured actions the harness executes. No MCP, no free-text tool for tasks. |
| MEMORY | One graph. Jev labels kind, durability, and trust. Every node eligible every turn; the indexer and budgeter make that cheap. |
| LOOP FOREVER | Default is to continue **while authorized, runnable work exists within reserved resources**. Stopping requires a positive, logged reason: a Jev judgment or a deterministic control path. Budget exhaustion is correct operation, never a judge failure, even when the last judgment said `progressing`: a task can be progressing honestly when its allotment runs out. The ledger records `budget_exhausted` as its own outcome class so the stopping policy is never trained against honest progress. _(Since 2026-09-29 reaching the limit does not end the execution: it waits for the operator's reset, and the ledger records the stop as `budget.asked`; §3.13.)_ |
| OPINIONATED | One blessed path, few knobs, strong defaults. Discord's model is the session model. AWS is the tool model. |
| JEV IN THE LOOP | Continue/stop, role, continuation strategy, shell class, memory labels, security risk, and MCP sampling proportionality are all typed judgments over bounded state. |
| LEARNING | Every judgment is recorded with inputs, action, and later outcome. Question packs, memory-science parameters, and shell mappings are versioned data tuned by that record. Precisely: feedback-driven policy and parameter optimization with holdouts and canaries (§3.10), not reinforcement learning in the technical sense. |
| SPEED, DURABILITY, COST | In that order, for storage and for every runtime trade. |
| QUIET BY CONSTRUCTION | The harness has no busy loop. It parks on its event sources and the heartbeat. Work in flight is a durable record, not a waiting thread. |
| NATIVE FIRST | The default way Theseus does anything is a small, typed, in-process Rust toollet. Shelling out is the escape hatch, ledgered as such; the ratio of shell calls to native calls is a health metric, and the most frequent shell patterns are the queue for the next toollet. Typed arguments are what let policy read intent, provenance ride on outputs, and the learning loop see what the agent actually does. (the owner, 2026-09-26.) |
| EXQUISITE VISIBILITY | Every turn, loop, provider call, judgment, and completion is timed and attributed as it happens, in the record, before anyone asks _(hook sites left this list with the hook system, 2026-09-28; §3.17)_. Statistics and visualization are built with the feature, not after it. Nothing that matters is sampled away, and any OpenTelemetry backend can be pointed at the running system for service-level stats without code changes. We move carefully because we can see. (the owner, 2026-09-25.) |
| APPEND-ONLY | The **event record** only grows. Compaction, supersession, suppression, and forgetting are new records; nothing in the record is rewritten. Projections (retention, heat, task state, trust annotations, indexes) are mutable and rebuildable from the record. Payload erasure under §5.6 is the single, receipted exception. |
| NOTIFY OVER BLOCK | The gate tells the operator what ran; it does not stand in the way. "Theseus should notify over block -- the operator should /know/ when something bad is going to happen", and the operator should be "asked, sure, but a hard no, almost never." The finite lists of tools and MCP servers are what the operator controls, and the gate never tries to infer what a command's contents do. Safety rests on a default-safe environment and on the operator knowing what ran (§3.9). (the owner, 2026-09-28; replaces IRREVERSIBLE WAITS.) |
| IRREVERSIBLE WAITS | _Superseded 2026-09-28 by NOTIFY OVER BLOCK: telling which calls are irreversible meant detecting what a command does, and that detection was removed (theseus-8az; Part III A3b). The principle as it stood:_ The gate protects the owner's options. A call is irreversible when, after it, no option the owner has restores what was there: a history rewrite, a destroyed remote, lost uncommitted work, a publication, a post outside Theseus. An irreversible call waits for approval at every enforcement level. Everything else may run with a notice when the owner chooses `notify` or `open`, because a notice is enough while the owner can still undo (§3.9). (the owner, 2026-09-27.) |
| FUNGIBLE ONTOLOGY | The kinds of context (channel, guild, person, topic, culture, expertise, and any kind added later) are data, not code. They live in a versioned table that the owner, operators, and Jev extend, and whose memberships are trained, re-associated, and indexed by embedding. Interpretations route context; they never grant access (§4.1a). (the owner, 2026-09-27.) |
| DEFAULT TRUST | Theseus runs in a default-trusted environment, set up by a security-wise operator. In the owner's words (2026-10-02 23:57): "A primary principle of our operation is: we are in a default trusted environment as designed by a security wise operator. That doesn't mean do nothing to enhance and bolster security, but it does mean that we do nothing extraordinary or complex. ... Trust, safety, and provenance are in our zone of 'we already trust this very much by the time we run our first second of code' — performance, simplicity, speed, simplicity, scale and power are the lifeblood of theseus." So security is bolstered lightly and cheaply: where a mechanism for trust, safety, or provenance would be extraordinary or complex, Theseus takes the light path, or leans on what the trusted environment already gives, and a secret is traded as little as it can be. Default trust does not mean no attention to security (the owner, 2026-10-03 01:42): isolation (L1, and running Theseus as a separate user), Jev's growing judgment of security, and the memory compiler stay. First applied to credentials: the stand-ins dropped (Part III Item 69), and grants at launch in L1 as at L0 (Item 71); then to integrity, places, the sandbox and the gate (Items 74 to 77); then to the engine's defences (Item 85), the operator's guild (Item 89), and secrets from outside the vault (Item 93). |

**The simplification review** (theseus-vm3n, 2026-10-03). Under this principle three read-only reviewers ranked what could go, in the security slice, the engine, and the periphery, and their consolidated cut-list went to the owner. Nothing is cut until he picks. Decided so far:
- **Done:** Tier 0, the housekeeping (voice parked outside the workspace until its row, the spec's PDF out of git, CI cut to what a stock runner passes, dead code gone, the gate's npm errors shown), and 5.2, an install that builds only the five binaries it ships (Part III Item 72); Tier 3, credentials granted at launch in L1 as at L0, with 18d's run-time socket deleted (Item 71). Then, on October 3:
  - **Tier 1.1, integrity's light pieces** (11:24). T1's latch stays as built, per session, and trust clears it ("I like the latch being per session"). `[policy] external_programs` (`gh` by default) marks a listed program's output, and a job carries its session, so a session that a holding session's job opens, or sends a turn to, holds too. Integrity by labels (20a), the fomites (20b) and the Advisory are dropped: laundering through files is Jev's `security.v1`, "if it's failing, we boost its context for good classification" (Item 74).
  - **Tier 2, the place rule in place of labels on nodes** (10:58, "a better start than owner labels"). Every place is private or shared, a shared place gets the public tools alone, and graduation becomes the owner's publish. Categories, the ontology's memberships, are preferred to labels (Item 76).
  - **Tier 4, the sandbox's trims, as recommended** (11:25). A job that reaches only listed hosts no longer holds its session, there is no self-test at the start and no delegated cgroup, and a root daemon's L1 job is refused. Seccomp, the broker's per-program parsers and the scrubber are kept, and web text stays at ask: Jev's security judge earns relaxing it (Item 77).
  - **5.3, one gate lock mode** (11:39), with the owner's calibrated overage allowance for the timing budgets on a busy machine, "a business wiggle room parameter" (Item 75).
  - **6.5, the spec in chapters** (12:28), its detail kept whole: "I don't want less detail, but breaking it up into 'chapters' is fine -- length here is not for humans, but for a durable implementation record you can review as we progress." Since v0.80 it is a directory of chapters, and the design sections these decisions cut carry banners, so nobody builds from them.
- **Decided, and under way** (12:28): 6.2, the exam trimmed to one exam and one probe, its memory arm a setting of the exam's scratch daemon rather than a field of `turn.submit`; 6.3, the cockpit's history bounded to a window and followed by push, with a time index for date ranges (its per-day Parquet export of the ledger, proposed with row 32, was decided at 14:20: below); and 6.4, the cockpit replacing the Observatory, after a parity check. The third cloud batch runs 6.2, 6.3's server half, and 6.4's parity inventory. _Built the same day: 6.2 (Part III Item 80); 6.3's server half, the polled reads through the index (Item 91), with the cockpit's half still to come; and 6.4 in two steps, the parity inventory (Item 80), then, after the owner's "fix the observatory gaps and then retire it" (17:14), the cockpit at `/` with the Observatory and `web/` gone (Item 86)._
- **Kept, by the owner's choice,** so the sections that specify them stand: the ontology (§4.1a), which is how Jev is told what to score, its categories and each category's entries grown with the operator; Jev's security judge (`security.v1`) and the promotion ladder, so that "this prompt is safe: %confidence" lets Jev "gradually increase its standing in evaluating security"; isolation, both the job host (22b) and the installer's `--separate` ("I don't think it's a bad idea to be able to spawn isolated shells, or an isolated theseus user"), though the job host moves after v1 (the owner, 15:26, below); the memory compiler ("a sophisticated memory compiler … as a central principle"), where whether FSRS decay ships in the first version is decided by the exam (§5.5a); and the books' several vector spaces (P8; the cut-list's 6.1, which would have narrowed them, was withdrawn at 01:42).
- **Voice's rows** (77 and 78) ~~leave v1 until the owner chooses speech providers (§3.11, P9). This one is Tabitha/Claude's proposal from the review, standing unless he objects; he has not ruled on it.~~ return to v1: at 14:20 the owner chose Deepgram for both speech to text and synthesis ("I want to use Deepgram to implement the voice to text and audio synthesis"; §3.11, P9). Built that afternoon (Part III Item 83).
- **Decided at 14:20, ~~to be built~~ and built the same day** (the owner answered every item still open). **Tier 7, the engine,** every pick: event-driven job completion (7.1); no whole-history reads on polled methods (7.2); records once per frame (7.3); an output golden that pins shapes, not numbers (7.4); acting on the config's copy at once, with the vault read after serving, with the digest check (7.5); a trusted channel is a private place, so the `[approval]` matrix retires (7.6); two fsyncs off every start, once an strace confirms the saving (7.7); the cheap half of the self-answer check, the CLI refusing to confirm, untighten or trust inside a job (7.8); one store format number, bumped by any step that adds fields (7.9, as amended); and the narrative kept server-side for v1, moving to the cockpit once the Observatory retires (7.10). He asked for explanations of 7.6, 7.8 and 7.9 first. Beside it: the gate's quiet bar at three quarters of the cores, with a 2-minute wait (Item 75); an approved fetch of a private address into a shared place left to the approver (theseus-94a6; Item 76); no SCPs yet ("for now, budgets and notify are fine -- visibility first"); the budget's question at its limit stays a question ("notify, not rails"); a per-day Parquet export of the ledger after v1, with row 32 ("Just watch size"); and C2's bootstrap, lean, without the trail's own key (Item 78). Until each is built, the sections that specify today's behaviour stand. _All of it was built by 22:58, and each section below says so where it changed: 7.4, 7.7 and 7.9 in the store step (Part III Item 82); 7.5, 7.6 and 7.8 in the defences lane (Item 85); 7.1 and 7.3 in the kernel step (Item 88); 7.2's polled reads through the index (Item 91), the lists with no params excepted (theseus-0jet); the quiet bar and 94a6's card in the smalls lane (Item 81); and C2's bootstrap (Item 79). 7.10 needed nothing built: the narrative stays server-side, and shows in the cockpit since the Observatory retired (Item 86)._
- **Decided since 14:20** (October 3; each in Part III where it was built):
  - **15:10, review item 15**, "Yes to both sounds great": the operator's note holds only what differs from the
    defaults, and the template carries no copy of the code's prices (§3.19, §3.13; Item 90).
  - **15:26**, "Taking all your recommendations": the voice licence (§1); the job host (22b) moves after v1; item 15,
    above. Recorded here from his 14:20 answers too: the repository's public history is accepted as it stands
    (theseus-s2o7, "We accept the current state of affairs"), and a separate user for the builder is dropped ("another
    complication that seems of at most modest utility", theseus-2r70).
  - **17:14**: the Observatory's gaps fixed, then the Observatory retired in favour of the cockpit (Items 80 and 86); the
    WAL's remainder by a format bump, "Bump the format for WAL remainder" (Item 92); a repeating wake's numbering after
    missed occurrences as built, "Built seems right, adjust the design to match" (Item 84); Deepgram's prices assumed,
    with a note to confirm them (theseus-zue5); his guild trusted whole, "Theseus should be considered perfectly safe
    and open to use globally on the personally managed [guild], regardless of where" (§3.9; Item 89); and the benchmark
    spike's seven decisions, "All yes!": the plumbing now, as lanes beside the spine; a standing benchmark budget; Sonnet
    5.5 as the main model; results published in the repository first; the batching paragraph in the default prompt if
    the full run holds the spike's signal; `env:` and `file:` secrets for everyone (§3.19); and a terminal toolset once
    the full run has counted the tasks it would fix (Item 93).
  - **17:22**: Jev's `steered` decides beside `risky`, above a high bar set from shadow data (option A of theseus-ibm3;
    Item 95); and the $50 budget counts the whole account (§1).
  - **17:59**: "Let's see if we can fix the performance of the ledger lane" (Item 91).
  - **18:41 to 21:00**: cloud sessions continue, at scale (the note on Items 79 to 96), then no new batch while the
    account may be swapped.
  - **22:58**: the first full Terminal-Bench run, B5, "I'm cool with the run, gathering data is amazing". It is under
    way, and its results will be published in `docs/benchmarks.md` (Item 93). _(They were, in Item 148; since
    October 6 the run's report is `docs/benchmarks/2026-10-04-terminal-bench-first-full-run.md`, Item
    220.)_
  - **23:24**: a permanent delete of an object version in the foundation bucket asks, "ask please" (theseus-wand, to
    build; §3.25); `security.v3`'s bar waits for shadow data through the soak, and file provenance (option B) is decided
    at v1 with real numbers (theseus-sh05, deferred); `[sandbox] egress` for his L1 `aws` jobs (Item 94); the hands
    reuse the account's existing NAT gateway (§3.25); and joins may be batched.
  - **Still open, so nothing changes for it:** whether a trusted guild answers in every channel, unbound
    (theseus-yzhv, the question to be put more clearly).
- **Decided on October 4:**
  - **00:39, the cloud hold of October 3 (21:00) lifted**: "if you want to use up to 16 cloud workers in parallel to
    drive work faster, please do". Cloud batches 5, 6 and 7 ran on it, beside the local lanes (from Item
    111 on).
  - **01:04**: "Please feel free to take your own recommendations until we can talk again at about 9am MT, and then
    review with me decisions that we might want to reverse." The night's calls were made for him, logged for that
    review, and reviewed with him from 09:26.
  - **09:31 to 11:26, the morning's review**, each "Take your recommendation" unless quoted:
    - **09:31, the task arrangement (27) and theseus-ruir**, "Keep both": the arrangement stays required on
      `task.create`; and a quoted piece from an outside tool's result is shown as outside text even under a trust
      mark (theseus-ruir, to build) (Item 113).
    - **09:34, `extend.propose` (43a)**: the trial runs before the ack, with the hosts the model asked for, at
      `extend.propose`'s own posture, and the notice names the hosts; the buttons read Load and Don't load, and L1's
      view gets `python3` (theseus-ext.9, to build) (Items 118 and 133).
    - **09:43, compaction's summary model (30c)**, "Jev makes the call": until routing is live a summary is written on
      the session's own model (`summary_profile = "session"`, the default), so no second provider reads a session's
      text by default. Behind it, his direction: a model per interaction mode, picked by Jev, the cheapest for "thank
      you", Opus 5.5 or Fable for a wild amount of sophistication, Opus 5.5 or Sonnet 5.5 for deep coding, GLM-5.3 or
      its Flash for long, well-understood programming (Items 131 and 139).
    - **09:51, route.v1**: "Build it now", "Live as soon as available -- we test live asap always" (Item
      139).
    - **10:11, Jev reranking recall (32c)**: live, behind three conditions (the labels test, so a note labelled wrong
      or stale never reaches Jev or the repack; a breaker of its own; a bounded wait, recall's own order on a miss),
      with the ledger grading rerank.v1's answers from his memory labels: "Live reinforcement learning is exciting"
      (Items 128 and 141).
    - **10:21, the security check (24)**: live notices when `security.v3` is at least 90 % sure a call the gate let
      through was risky, after the call and never delaying it, with right, wrong and noise, and a brake back to shadow
      (more than 30 a day, or 3 labelled noise in a day); `security.v1` stays beside it. And "I'm very eager for labels
      being used to adjust jev prompts": the learning loop (Items 120,
      142 and 164).
    - **10:38, a task's layer 1 (39a)**: it asks only for a task the owner created, or whose objective and acceptance
      came from his brief; the model's own plan items change freely, versioned and visible (Items
      125 and 146).
    - **10:45, the bindings' second format (38a)**, "Take all of these excellent recommendations": a trusted setting
      per server, global slash commands, a task inheriting its place's limits, the `place:` refusal, and a removed
      place keeping its cap; an unknown profile fails only its own place, and a place whose limit is below one call's
      worst case is warned of in health and at the start (Items 117 and 146). In
      the same message, a check task's view shows the checked task and its subtasks by title and state alone
      (theseus-w8ys; Item 146).
    - **11:00, the small calls**, "Take your recommendations. Add rust to the list of autostarted language servers":
      categorize.v1 proposes topics from an empty ontology; language servers start on an edit for ty, TypeScript 7
      and rust-analyzer, rust-analyzer with a target directory of its own; the twelve seed roles stay; pending
      errors stay in memory (Items 147 and 153).
    - **11:26, AWS's brakes**: "Yes, a 10x hard brake makes sense -- let the budget notify be the authority unless
      'runaway train' mode is triggered, which is, observationally spend is 10x over the limit." The hour's and the
      day's lines stay alerts; at ten times either, new AWS actions are refused until the hour or day turns or the
      owner raises the line (§1; Items 116 and 147). At 18:07, "defense in depth
      -- both methods": a call's worst case and the observed spend both trip it.
  - **12:45, the memory pass (31a)**, "option c, I agree": the pass writes only between turns and stays on in the turn
    bench, a correction supersedes before the near-duplicate line, and compaction summaries are labelled like the other
    bodies (Item 136). And "AWS <> model budget": the runaway rule is AWS's alone, and Jev's day budget
    is separate.
  - **12:57**: "merge everything possible, install everything possible, and try as much end to end theseus as
    possible". Install #1 followed at 14:09 (Item 136).
  - **13:05, the operator's config out of the vault**, to "a default /etc based config; you're in charge of maintaining
    it": `/etc/theseus/theseus.toml`, holding no secret (its secrets stay vault references), which the code finds by
    default since the setup lane (§3.19; Item 138).
  - **13:10**: one-command setup in the README, "so other agents can set up theseus trivially" (Item 138);
    Linux only, by design, using what the kernel offers (file watching, light processes, cheap spawning; §1, and
    Items 149, 151 and 152); and the README's logo animated, "the rolling seas"
    (Item 137).
  - **14:37**: the cockpit's sea, "A gentle roll always is awesome" (Item 143); and an owner role
    that can't mint sessions is repaired by the bootstrap, "Yes, and notify" (theseus-ps12, to build).
  - **15:09, gliding (38b) on the place rule**, "Gliding with the place rule: yes!". Its first design rested on the
    labels the place rule replaced. Into a private place a glide always may, and what a read brings from a shared
    place is outside text; out of a private place, or between two shared places, it asks the owner first, as
    `/publish` does, and an approved post out of a private place is recorded as a publish (§3.24; M7's design, §2.3).
  - **15:14, the Linux survey's picks**: 1 to 4 and 6 as recommended, and 5, a light cgroup for each job, on the
    condition that it is lightweight and its weight paid for by its use: about 250 to 300 production lines, no new
    unit hooks, and a job's start within its target (Items 149, 151 and 152).
  - **15:52 to 16:37, the long-range plans**: a benchmark program, and the move of his earlier agent's memories into
    Theseus. At 16:19 that move imports every memory, excises nothing, and labels each by provenance, sensitivity and
    topic, so that what may be disclosed is decided later. At 16:36, the efficiency of every benchmark run (memory,
    CPU, tokens) and a benchmark of doing things at once; at 16:37, one of recalling facts mentioned in passing (Items
    167, 168 and 169).
  - **18:02, routing live**: the models added, and route.v1 live, its decisions judged in the cockpit's Judgment view;
    "wrong model" three times in a day rolls it back for the day (Items 139 and 145). At 18:07,
    "Glm-5.3-flash too".
  - **22:09, the v1 rule**, "A": v1 comes after at least 7 days of his daily use with no serious bug (a serious one
    restarts the count), every speed target met, and each of B5's losses explained or fixed; about October 13 at the
    earliest. It replaces the two-week soak (P9's proof).
  - **22:12**: the light job cgroup taken as built, at 520 lines against the 250 to 300 he had set, since two of the
    survey's premises proved false here, "A" (Item 152).
  - **22:32, the refusal fallback**, "A": a request the model refuses is retried once on that model's fallback, Sonnet 5
    for Sonnet 5.5, as Claude Code does; the reply says so and the log records it; no prompt changes (Item
    154).
  - **22:37, the AWS live checks**, "Go!": C2's alarms, the runaway brake and the restore. The alarms and the restore
    passed, and the restore found the durability tender's 403 on a missing object (theseus-iame, fixed in Item
    171); the runaway brake waits for a deployed hands stack (theseus-ongv).
  - **22:43**: his DM's hold, from a fetched invite's outside text on October 3, cleared from the CLI.
  - **22:53**: a PDF he attached in his DM was not read, so Theseus reads the files people give it (Item
    155).
  - **23:03 and 23:12, the routing table**, in his config: trivial on Haiku, then GLM; chat on the session's own
    profile (Sonnet); sophisticated on Fable, then Opus; deep coding on Opus, then Fable; routine coding on GLM-5.3,
    then GLM; and compaction summaries on GLM-5.3 Flash (`summary_profile = "glm"`; that provider reads the range it
    summarizes, accepted).
  - **23:53, the latency items**: the one-hour prompt cache for the main profiles, route's and rerank's waits at
    300 ms ("Jev wait to 300ms"), and trivial's bar at 0.4, which needed code (Item 158).
  - **23:55**: Theseus's system prompt says that its context is assembled for each request, so that it stops
    narrating a recalled note as part of his message (Items 156 and 161).
  - **23:57**: "I want all available cloud sessions and local sessions chugging as fast and efficiently as possible, as
    parallelism allows" (batches 6 and 7 and the night's lanes, from Item 157 on).
- **Decided on October 5:**
  - **08:19 to 11:20**: the machine's model account switched and its disk file compacted at a quiet point. From 08:25
    nothing new started ("please in the meantime focus on finishing the existing work"), and at 11:20 everything
    resumed ("We're back in action -- please resume everything").
  - **12:03**: "Take your recommendation. Taking your two asserted steps forward. Please aggressively use all remote
    and local lanes as safe." Install #4 at the first gap between joins; with it, consolidation's nightly writer off
    until theseus-8edz is fixed (`[memory] synth_limit_usd_per_day = 0` in his config), and the learning loop's
    nightly writer left on, up to $2.00 a day (Items 160 and 164). _(theseus-8edz was fixed in Item 188, and the writer went back on, at $0.50 a day, at install #6: October 6, 09:16, below.)_
  - **12:17, situations' first day (35a)**, tactic A, enforced from the first day: "either way, we're responding to
    possible failures. At least with A, the failures come straight to the user. Also, I trust your fixes." A turn
    whose compiled set does not close fails outright, before anything is sent, and says why; theseus-783a's two false
    positives are fixed first; no shadow mode and no config key. ~~A lane builds it (to build).~~ The `situations`
    lane built it, joined that afternoon at 14:33 (Item 183).
  - **13:12**, "1. A please; 2. follow your recommendation": the eighth cloud batch launched at once, past the week's
    usage limit, rather than after its reset; and theseus-f3wr's tactic A: an earlier process's in-flight provider call
    is booked as spent at its reservation when a restart marks it unknown, so a budget's reset frees it (Item
    197).
  - **16:43**, "1. Go! 2. Go for it! 3. In token cost? If so, go for it": install #5 (16:48), which put the v1 build
    on his daemon, so v1's 7-day count began there (P9's proof; theseus-u8aa); the AWS live checks of the seventh
    batch's joins, which passed and found the two faults that held durability back (theseus-bfk9 and 9ai1, fixed in
    Item 198); and the benchmark program's full runs, whose dollars are model tokens, once the
    bench fixes had joined (Items 184 to 186): recall on Theseus
    first, then the async families, then efficiency at full size, with B5's held-out rerun beside them. They wait for
    a quiet machine, and had not run when this was written.
  - **17:11**, "this goes for all branches actually!": the repository's branches are `main` and the work in flight.
    Each join deletes its branch; a branch left unmerged is archived locally first, then deleted.
  - **17:35, the S3 backup**: "Yes" to durability on his daemon at install #6, after the fix to the tender's and the
    restore's list permission (theseus-bfk9), with health's durability line (theseus-9ai1) added as a second condition
    at 17:41. Both landed in Item 198; a live probe of the joined policies passed 12 of 12 on real
    S3; install #6 turned it on (theseus-2fnx; §1's durability row).
  - **18:47 to 21:40**, while he gamed: "Can we reduce but not completely stop the processes running on our
    machine?" One compiling tree at a time, the builds' page cache held under 3 GB, nothing stopped; at 18:51,
    "continue to do a lane or so, and keep the cloud lanes going"; at 21:40, "you are free to go nuts on lanes", and
    three trees again.
  - **21:45 and 21:53, voice's turns**: a lane mined a private voice codebase for its interruption and resumption
    logic, "that's where the voice interaction is weakest", taking behaviours and designs only: "Never its code is
    fair." At 22:29, "yes" to the cloud task built from them (Item 202).
  - **22:55**: "please remember to review, merge and close branches aggressively". A freed build tree goes at once to
    the next reviewer or joiner (a fourth tree while memory allows), and an accepted branch joins at once.
- **Decided on October 6:**
  - **08:26**: "We still have over 10 branches unmerged on github, please manage those." Fifteen were in flight. The
    stacks whose joiners were still to be briefed took one lock and one gate each, every branch still its own merge,
    and by 12:02 fourteen had joined (Items 201 to 214); judge-turn-cost went back
    for a fix, and joined with it, judge-sink, that afternoon (Item 221).
  - **09:16**: "50 cents a day is perfect. Installing and restarting whenever you want to is great. Also, let's skip
    vestige -- i realize now that we implemented our own memory system that i think we want to strictly prefer over
    going to vestige". So consolidation's nightly writer is back on, at $0.50 a day from install #6 (`[memory]
    synth_limit_usd_per_day = 0.50`; theseus-8edz was fixed in Item 188); installs and restarts are
    made when the work is ready, without asking first, while a config value he has not approved still asks; and
    Theseus's own memory is strictly preferred to a live link to his earlier agent's memory server: the MCP link
    prepared for it on October 5 is dropped, and what M6 lifted from it as prior art stands (§1's memory row).
  - **09:42, the move of his earlier agent's history** (15:52 above): imported whole, labelled with provenance,
    sensitivity and topic, its every use inside his own instance approved, and with no staging, no scratch copy and
    no sample: "I'm interested in the impact of the generalized improvement, not to evaluate the correctness of the
    nodes themselves." The one condition kept is timing: the import follows the fix that keeps a session list fast
    past imported sessions (theseus-7087, in review when this was written; it joined that afternoon, Item
    219). The importer is Item 201. The import ran right after install #8, 17:26:22 to 17:28:26:
    21,779 episodes, none rejected, the session lists still answering in a few milliseconds.
  - **11:28**: everything goes in as it is, and his earlier agent's memory store is exported once into the import.
  - **11:47**: "yes!" to Pi, a minimal coding agent, as the benchmarks' fourth arm beside Theseus, Claude Code and
    OpenClaw, on the same model, budget, attempts and clock (theseus-jp9p; its harness was in the cloud when this was
    written; it joined that afternoon, Item 218).
  - **12:55 and 13:31, no person's name in the public tree:** "any reference to names in the source code, or any visible
    text on github, should be revised to not mention a name at all. at most, 'zeroaltitude'. for other names, you could
    say collaborator"; then "You can feel free to name yourself with /Claude", and "No need to revise history … don't
    worry about rewriting history". So the tree names no person, the spec's master with it: the owner is "the owner"
    (`zeroaltitude` where an account is meant), the assistant is Tabitha/Claude, and anyone else is a collaborator;
    commit trailers name Tabitha/Claude; history stays as it is. The names lane cleared the tree that afternoon (Item
    217). Two places outside the tree's text stay, by his later answers: the two comment lines in the
    security.v1 pack, until security.v1 retires, the next pack version dropping them (22:57, "take your
    recoomendation"), and the signing key's user ID, the key and the history to go together if the name must ever leave
    entirely (22:59, "take your recommendation").
  - **13:35, v1-beta and v1:** "i'll now call v1-beta feature complete, and the post 1 week, v1". V1-beta is feature
    complete; v1 comes one week after it, with the rule of October 4 at 22:09 holding over that week (daily use, no
    serious bug, every speed target met, B5's losses explained or fixed). V1-beta was declared at 22:04 on 02de4b70,
    once install #8 with the import was in and voice-dave's fix for a deaf call had joined (P9; Items
    219 and 230).
  - **13:50, two asks.** "a novel, high quality report for any and every benchmark we run, delivered as a markdown file
    with associated plots as necessary in docs/benchmarks in the theseus repo; retrospective from past benchmarks
    encouraged": a standing rule since, every benchmark run ends in a report under `docs/benchmarks/` (the headline
    first, the question, the setup, results with their uncertainty, analysis, what changed since the last comparable
    run, threats to validity, the run's cost, reproduction), with dependency-free plots in one house palette, each arm
    keeping its colour; the bench-reports lane wrote the retrospective's eighteen (Item 220). And "I
    want to re think the cockpit -- the data pages are amazing, the ship theme is amazing, but the ship page isn't very
    understandable as to what the ships and oars are, and I think the entire thing can be even more animated, exciting,
    deep, insightful and amazing, all while still delivering the specific data insights in highly readable ways": the
    rethink's phase 1 made a prototype and put eight questions to him (theseus-hnof), and phase 2 followed his answers
    (C1 to C8, below).
  - **14:21 and 14:22, the AWS tools as a tree:** "similar to like boto3, all with well crafted front end context for
    models, but also, all reducing to an underlying authenticated rest api layer"; "it MIGHT be the case that having a
    really powerful toolset is going to make benchmarking better because fewer tool calls"; "incremental discoverability
    ... hierarchical, and each level gives a functional summary, allowing theseus or jev to select into particular
    hierarchies"; and "of the over 200 services, we probably only use about 30 … you can select the ones that hit 90% of
    our aws use cases". A design lane ranked the services by their observed use and designed the tree over `aws.call`,
    with nine questions (T1 to T9, below; theseus-0nnk, to build).
  - **18:11 to 23:31, the question walk**, one question a message (three of its rows were not about Theseus and are not
    here):
    - **The tool tree** (theseus-0nnk): T1 (18:15, "Your rec!"), typed tools for the 26 services that cover 90% of the
      observed use, crafted leaves only for the operation families in use, a typed caller for the rest of each service,
      and promotion by the ledger's use; T2 (18:23, "Your rec! Nice!"), the catalog keeps each operation's first
      sentence (+0.34 MB), not its full documentation (+4.8 MB); T3 (18:26, "we'll start to see this play out in
      benchmarks and tune"), deferred tools by reference now, by value past a few thousand; T4 (18:27, "we test it live,
      no more shadows 🙂"), Jev's branches, a branch of the tree loaded at the inbound point (`branches.v1`, and a
      describe that opens its branch), built and on by default, measured in use and on the benchmarks and tuned from
      there; T5 (18:31, "Take your rec"), BM25 for tool search, not a regex; T6 (18:33, "I think a is right, but we need
      to have a GOOD way to choose what to show"), Theseus's own rarely used tool families deferred per place by a
      selector: a stable loaded set per place and role, learned from the ledger's use and recomputed at compilation
      boundaries so the prompt cache holds, Jev's per-message additions on top, the model's search as the backstop, and
      every miss measured and shown in the cockpit; T7 (19:05, "From a home tool perspective, we don't connect to a non
      home aws"), the AWS tools bind the home account only (§1); T8 (20:03, "your rec! game is done!"), the programmatic
      tool calling experiment run at once on the design's harness, API spend only: it did not pay (21:15; Opus 5.5 on
      the loop-heavy tasks: 40% more requests, 25% more prompt tokens, the dollars level, 46% more wall time), and what
      follows it is still open; T9 (22:33, "follow your recommendation"), the leaves declared by default, deferred,
      measured on Opus, Sonnet 5.5 and GLM, a family no model uses dropped and its caller kept.
    - **"No more shadows"** (18:27, with T4): a new feature ships on and is measured in use and on the benchmarks, then
      tuned or rolled back, instead of a shadow week first. Turning on something that spends money, acts outside the
      machine or weakens a safety gate still asks him first.
    - **The cockpit's phase 2** (theseus-hnof; 22:37 to 22:51): C1 ("keep your recommendation"), the galley mapping
      stays (ship = session, bench = turn, oar = tool call, blade = result); C2, the watch keeps its five plates and
      gains a sixth, "Since you last looked", the last visit kept in the browser; C3 (22:41, "i take your recommendation
      -- i'm trusting you to not lose data that the old cockpit had, and, making everything as most awesomeness as
      possible"), the console retires the compass and the chronometer, which repeat the top bar, and keeps the engine
      and tokens a minute, with a standing rule: no datum the old cockpit showed is lost (moved is fine, gone is not),
      held by an inventory of every datum and its new home, and every view made as awesome as it can be; C4 (22:43,
      "hell yeah, take your recommendation"), sound, off by default behind one toggle, three quiet cues on real events
      (an oar out, something waiting for him, a failure); C5, the sea carries information, dead calm when nothing
      happens (the render loop stops) and rising with real work, stilled by calm mode and reduced motion; C6, the tour
      as built (by itself on a first visit, then on `?`) plus a "what's new" tour, once, after an update adds something
      unseen; C7 (22:47, "take your recommendation, but let's parellelize and get this done quickly"), all seven steps,
      light mode included, in parallel lanes; C8 (22:51), `action.list` gains an unsettled option, every action not yet
      finished however old, read by the watch and the Ship. Its four lanes joined on October 7 (Items
      238, 239, 242 and 243).
    - **The learned version's warning** (23:18, "take your rec"): it goes into the security card's question itself, so
      Discord, the cockpit and the CLI all show it, with a test that holds it there (theseus-iz69, to build; Item
      222).
    - **A voice call's deaf clock per speaker** (23:31, "take your recommendation"): each listed speaker's clock starts
      at the later of the call's join and their own arrival, the 10 s default kept (theseus-kcng, to build, riding with
      the fix behind his live voice check; Item 230).
  - **18:26 to 20:03, a lighter machine while he played:** "let's shoot for 1/2 of current load", then "no rush, don't
    kill" and "just don't resume once at a pause point": one compiling tree at a time instead of three, cargo at four
    jobs, the builds' page cache trimmed to 3 GB, nothing cancelled, each local run finishing its job and taking no next
    one while two others ran; full load again after "game is done!" (20:03). The gates of those hours read the machine,
    not the code (theseus-4284).
- **Made for him overnight, and standing** (each listed in the morning notes for him to overrule):
  - a security notice's line stays at 0.90 until a week of his labels says otherwise; a glide from a shared channel
    into his DM, as built; replay and audit spend counts in the judge's day budget (not built: each run keeps a cap
    of its own, Item 144); ladder rollbacks are counted per pack id; `theseusd check` is to fail when an enabled part lacks its secret (theseus-sgsf, to build);
  - consolidation's shadow `citation.v1` verdict qualifies a synthesis for `+synthesis`, and a synthesis is written on
    the session's own model; the memory arms' knobs as built (retention's weight 0.5, activation's entity cap 1,095,
    the node cache counting record bytes), each arm off unless `[memory] arm` names it;
  - a task's claim refuses only a second claimer, compare-and-set guarding every other edit; its lease is 30 minutes;
    the Discord binding hears every execution, so the board sees a task change from any session;
  - the learning loop moves nothing on fewer than 5 labelled holdout judgments;
  - a `proc.run` batch whose steps differ in sandbox class is refused, and the model is told to split it
    (theseus-nrvq; Item 175);
  - the WAL's directory sync before serving stays (about 0.2 ms on a quiet disk), with its skip when a checkpoint
    vouches for the segment ~~to build~~, built (theseus-3q29; Items 176 and 196);
  - a job's stop waits up to 2 s to verify that its whole process tree died (Item 173).
- **Made for him since October 5's afternoon, and standing** (each a review's call, taken as recommended unless he
  overrules it; each Item says more):
  - a routed session keeps the base it was moved from (`Routed.from`), and after `profile.use` a routed `-P` pane runs
    on its `-P` profile, as an unrouted one does (Item 181);
  - a cancel by a delegated cgroup counts as `l0`, theseus-7ydh's first option, as a join fix (Item
    190);
  - the recall benchmark plans for ~~13,700~~ 13,640 tokens of overhead by default, a published run for its build's
    measured overhead (13,611 on October 6's; Item 227), and the async benchmark's dollars are
    published only after theseus-eq1a's fix (Items 186 and 199);
  - no shadow `+retention` warm at startup, and `[memory] arm` stays `baseline` (Item 187);
  - a judgment log's count past its limit reads as a floor, `M+`, in the CLI as in the cockpit (Item
    209);
  - a turn's own call is to be reserved on the estimate's upper bound, as a summary's is (theseus-ps9i, ~~to build~~,
    built; Items 210 and 229);
  - a cancel's round trip has a 250 ms budget in the lifecycle bench, and a `--stdio` daemon's shutdown is fixed
    before an MCP host drives one (theseus-yg1y, to build; Item 214);
  - a Discord place added again posts no second notice, and a new guild's invite check and voice wait for a restart,
    the board saying so (Item 207);
  - in a voice call, an echo is a near-whole, in-order copy of the reply's words, at least 3 words, or 2 at a
    sentence's head (Item 215).
  - every benchmark arm runs at medium effort, Claude Code's version is pinned for a published run, and a timed-out
    agent is stopped before its trial is scored (R35's, told to him at 14:32 on October 6 with no objection; Items
    218 and 234);
  - the judge sink keeps its 480 s busy-bound guard, a SIGKILL's loss of judgments not yet written is accepted for v1,
    and categorize's mark is to ride the sink's frame (theseus-xkbs, to build) (R34's, 16:05; Item
    221);
  - the learning cut's mark is bound by the earlier of the clock and the newest judgment, and a learned version's own
    promotion carries the warning too (R34b's, 17:42; Item 222);
  - the binding's actors end at the daemon's stop, and two smaller findings of the Discord stack's review wait for the
    Discord lane (R37's, 18:07; Items 223 and 224);
  - the scrub's regression (theseus-g88t) is fixed at the join, not after it, and no wider skip follows a JSON `\t`
    (18:07 and 19:04; Item 226);
  - route.v1's clear of the recall drops in `keep_first` stays as a guard, a turn's own call is reserved on its upper
    bound with the audit's to follow (theseus-6je6), and the narrated line's new words stay (R34c's, 19:08; Items
    228 and 229);
  - the sampler's bound (theseus-ufe5) stays open with no constant changed, and a published recall run plans at the
    measured 13,611 tokens (R38's, 19:33; Item 227);
  - a deaf call's 10 s default, a held reply's 3 s and a sound's 8 s floor stand for the first live check, and the deaf
    call's issue stays open until his live voice call (R34d's, 21:05; Items 230 and
    231);
  - the cancel row's budget (250 to 100 ms) and a bench check on a cancel's frames are a follow-up of their own
    (23:20; Item 235);
  - the time machine's past profile, uptime and "down then" live only in the cockpit's header, marked "then"
    (October 7, 01:10; Items 238 and 243);
  - a removal in the bindings file waits no longer than an addition (R44's, 02:33; Item 240).
- **Still open, so nothing changes for them:** ~~what a crash does to an in-flight call's held money (theseus-f3wr);~~ (decided on October 5 at 13:12, above) whether a trusted guild answers in every channel, unbound
  (theseus-yzhv); a routed session's chat and fallback keeping the routed profile (theseus-17jn, as built until he
  says); the rolling sea on a software renderer (theseus-yx5i); Jev over HTTP/2 (theseus-s55d) and a binding's rows
  riding the turn's next frame (theseus-ht8b); only a claim's holder closing a claimed task (task-board's review);
  the runaway brake's live check (theseus-ongv)~~ and stack A's; and the benchmark program's full runs~~ (stack A's live checks passed on October 5, and the full runs were decided at 16:43, above). Also open, the walk's rows without an answer when this was written: what follows the programmatic tool calling spike; two rules for AWS secrets (a secret echoed in a description held when present, and the session mints refused to the model); a turn refused at a restart, and a narrow window in a `--stdio` daemon's stop; and the cockpit's sound on every page, its daylight default, a waiting budget question's place, and nine small calls of its reviewers.

