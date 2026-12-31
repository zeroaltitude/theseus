# theseus-store

The keel (spec §6, Part II M1): an append-only WAL of checksummed, length-prefixed atomic frames, which is the
truth, and a redb index rebuilt from it. Read by theseus-kernel, theseus-core, theseusd, theseus-sim, and
theseus-exam, and by the reserved theseus-follow and theseus-index.

Key modules: `wal.rs`, `index.rs`, `record.rs`, `store.rs` (`MANIFEST_FORMAT`). Read by: kernel, core, theseusd, sim.

## What's here

- `wal.rs`: segment files of atomic frames, each with its synced mark, and torn-tail truncation.
- `index.rs`: the rebuildable redb projection, and `move_aside` for an index that is not a database.
- `record.rs`: records and their kinds, and the header's frozen schema field (`FROZEN_SCHEMA`).
- `store.rs`: the `Store` contract the kernel writes through, and `WalStore`, which composes the WAL and the index,
  with its writer thread. `MANIFEST.json` names the store's one format number (`MANIFEST_FORMAT`).
  `Store::keys_ending` lists a kind's keys that end with a given suffix, up to a limit, from the index's key table
  alone, reading no record (a node named by its short id, theseus-glyw).
  `blocking` runs a wait for the disk without holding a runtime worker, and the task gives way after it.
- `chain.rs`, `chain_walk.rs`, `store/chain_writer.rs` (theseus-bmkxk, format 31): the ledger's hash chain. `chain` is
  the pure part (a link, `seal`, `open`, the start row, the history digest), `chain_writer` the writer's half, and
  `chain_walk` its one reader (`verify`, streaming; `read_before`, the unchained history).
- `pressure.rs` (theseus-tood): a background pass waits between two chunks while the machine is busy (PSI's
  `some avg10` at or over the gate's 20 % CPU or 10 % IO, up to `BOUND`; nothing waits without PSI), and
  `idle_this_thread` puts a thread in `SCHED_IDLE`, one-way, so only one that answers no one and starts no thread
  others use (a thread inherits its creator's policy). `words` is `theseusd check`'s `background:` line.

## Invariants

- **One writer** (theseus-vni9). Every append goes through `WalStore`'s `store-writer` thread: the caller hands it
  the frame and waits (in `blocking`, so no runtime worker waits), and the writer writes every frame queued, indexes
  them in one transaction, answers each, and syncs once for all of them. The answer comes after the index, so a
  caller's lock spans its read to its frame indexed (K1). Never append from the writer itself, and never hold
  `appending` while you append: the writer needs it shared.
- **The answer comes before the sync** (theseus-7yhp; the owner's call of 2026-11-12, S19-1: "the index may show a
  provider call's plan frame before that frame's sync has landed"). A frame is in the index when its append returns
  and durable once that batch's sync, or any later frame's, has returned Ok, so a turn's model request leaves while
  the disk takes the frame. What this trades away, deliberately: a crash in that window loses frames the answer
  promised, and a sync that *fails* in it leaves the index holding frames the log has cut — so the store then takes
  no further frame and no checkpoint, says why to every refused caller (`Inner::say_lost`), and the next open reads
  the log, which is the truth. A position the log cut is never written again inside that process; the index's own
  stale keys past the log's end are only mended by a rebuild (`theseusd restore`), which is the residue of the
  trade. A caller that may not go on before one
  frame is on disk waits for its position (`WalStore::durable`: an empty job to the writer, no sync of its own). The sync still runs inside `commit`, under `appending` shared, so a checkpoint still claims only synced
  positions. Tests: `store/tests_overlap.rs`, `store/tests::a_batch_whose_sync_fails_was_answered_before_it_and_stops_the_store`.
- **The ledger chain is computed only in the writer** (theseus-bmkxk). In `commit`, before a frame is written, each
  `LEDGER` record that is a JSON object gets `,"chain":"<seq>.<hex>"` spliced onto its end, SHA-256 over the previous
  digest, the seq (8 bytes, little endian) and the payload as the caller gave it (never re-serialized, so no serde
  version changes what was hashed); a reader takes the suffix back off by bytes (`chain::open`). The head is a clone
  the batch works on. Successful indexed placements advance it before the batch sync; a later failed sync stops
  the store. A refused frame gives its links back; a failed roll also invalidates earlier placements it cut.
  An index failure advances the chain only after a successful sync, preserving the durable log's links. It is loaded lazily,
  at the first ledger write, from the newest chained ledger row (an index read, never a walk). A store with no chain
  gets a `ledger.chain_started` row in the same frame, ahead of the caller's first row (`Job::hidden`: its position is no
  one's answer), counting the unchained rows by the index alone. A ledger payload that is not an object is stored as
  it came, unchained, and a walk calls it broken once the chain has started. Readers never trust a stored link:
  `chain_walk::verify` recomputes all of them and stops at the first break, reading a page (`PAGE`) at a time
  (`tests/chain_stream.rs` holds the memory bound with a counting allocator). Never write a ledger row's `chain`
  by hand, and never append from anywhere but the writer. Tests: `store/tests_chain.rs`.
- **A segment's name is as durable as its frames** (theseus-xprd). A roll syncs the segment it leaves; the `sync`
  that makes a new segment's first frame durable then syncs the log's directory before it returns, and a new
  log's first sync syncs the directory holding the log too. An open that appends to a last segment it found syncs
  the log's directory with its first frame as well, once (theseus-c67g): that segment's creator may have died
  before its own sync did, and ext4's ordered mode hiding it is no promise of POSIX's. It skips that sync when the
  open knows a position in the found segment was synced (theseus-3q29): the index's checkpoint, or a frame's mark,
  at or past the segment's first position, says a sync covering its first frame returned Ok, and such a sync syncs
  the pending directories before it returns. `Recovery::vouched` says which; an empty found segment is never
  vouched for. A store whose manifest names an older format (`behind`) syncs the log's directory anyway, once,
  before the manifest moves (`upgrade_manifest`, theseus-xva3): its marks may be a build's from before c67g, which
  synced no found segment's name, and once the manifest is current the next open lets them vouch. A sync left to
  the first frame could fail, or never return, after the move; one that fails here fails the upgrade, and nothing
  moves. A file made durable needs its directory synced too. The
  store's open adds the holder of every directory it created, the store's own included (theseus-gf00), to those the
  first frame's sync makes durable.
- **A sync that fails takes its frames with it** (theseus-ljgm). Its batch is answered failed, so `Wal::sync` cuts
  the segment back to the end of the last frame a sync that returned Ok covered, syncs the cut, and rolls the
  writer back: the next frame takes the first cut position, and `synced` (the mark) is left as it was, so no later
  sync's Ok (fsyncgate) claims a page the failed one may have dropped. Syncs run one at a time (`Wal::durable`),
  and a roll's sync is one of them. The log is broken instead (it refuses frames, saying why) when the cut or its
  sync fails, or when the open found frames past the last position known synced and no sync has covered them yet:
  their writer may have answered them. Followers meet the cut as a rewind (theseus-follow checks the frame behind
  its cursor after each read). An index write that fails after a good sync is tried again, up to three times
  (`index_batch`, theseus-lu5n): its frames are durable, and `apply` over what a failed one left equals one whole
  `apply` (`tests/index_reapply.rs` holds that for every cut of a tombstone batch `apply` can express; `index::tests` holds the state a failing `remove_meta_keys` leaves), so a retry is safe. The batch is
  answered Ok once indexed. After the third failure the append fails; frames whose sync succeeded come back at the next
  open. On this index-failure path the ledger chain head moves only after a successful sync, so the next row
  chains on the durable failed batch and the open, which
  replays the frames, finds one chain. Past the bound the store also refuses every checkpoint until it is reopened
  (`index_gap`, `checkpoint_as`): a claim past the failed frames would hide them from the open's replay for good. The
  gap is said once, when it opens (`index_gap()` holds the log position then; `ledger.verify` names it when a
  removed break lies past it), and the periodic checkpoint stays quiet while it stands. It is never invisible (the owner,
  2026-11-09: "Yes, we never want invisibility."): `ledger_gap()` (`store/gap.rs`) carries it whole, the position, when it
  opened, the batches the log has taken since (the failed ones and the good) and the first failure's reason, into
  health's `ledger_gap` and one post to the owner (`theseus-core`'s `ledger_gap.rs`, once per gap). The log never refuses
  a frame for it; the close's is logged, and an
  explicit `checkpoint()` (restore, the shape build, the outbox, `rpc`) gets the error. The log keeps taking frames.
  `ledger_head()` is the log's head during the gap. A walk reads the index: it ends at the last indexed row until a
  later ledger row is indexed, and then reports `removed` past the hole (seq 3 then 5) until the next open replays the
  failed row (`tests_chain::a_walk_during_an_index_gap_finds_the_hole_and_a_reopen_heals_it`).
  A caller answered `Err` for a ledger row must not append it again: its frame comes back at the open, and a second
  append leaves two chained rows with one meaning (audited, theseus-lu5n: no append site does; the audit read the
  append sites, not every caller of the `Kernel::ledger` frames for a retry of the surrounding transition).
- **The version rule: one format number** (P5b; Part III F4a; theseus-ptx1, Tier 7's 7.9 as the owner amended it). Any
  step that adds a field to a stored record (nested ones included), or changes the frame or record encoding, bumps
  `MANIFEST_FORMAT`, so an older binary refuses the newer store. It lands with the reader for the layout it replaces
  (serde defaults, or a reader such as `Execution::from_stored`) and adds a sample of that layout, as literal bytes
  its build wrote, to theseus-core's `tests_layouts` when the layout is on disk somewhere. A new record kind needs no
  table. The number itself is assigned when the step lands on `main`, never in a lane: a lane that adds a field says
  so in its report.
- **A META key ends with a tombstone** (theseus-1kw2v). `NewRecord::delete_meta(key)` is a `kinds::TOMBSTONE` record
  whose key is the META key it ends and whose payload is empty; appended in a frame with other records, it takes the
  key out of `bykey`, `born`, `bybirth` and `keycounts` as the index applies it, so `latest_by_key`,
  `latest_of_kind`, `latest_with_prefix`, `keys_ending`, `count_keys` and the newest keys by birth no longer answer
  it, and a write of it later starts it afresh, its birth the new record's. The records it held stay in the log, in
  a scan by position or kind, and the tombstone is itself a record of its kind (never keyed in the index). META only:
  nothing projects it, so no terms or sums need undoing. An index applies a batch that holds a tombstone in position
  order, a transaction for the records up to it and one for the key it ends (`RedbIndex::apply`); a long replay that
  holds one skips the bulk build for the same order (`apply_bulk`), and the build of the shape after serving does not
  birth a key the index no longer has, and takes back a birth it gave one before the tombstone (`put_built`). A build
  older than this one reads a store with tombstones as a store with one more kind of record, and brings the keys
  back, so a build that writes tombstones needs the format number bumped when it lands on `main`.
- **A record's header schema is frozen**: `NewRecord` has none, the WAL writes `FROZEN_SCHEMA` (0), and nothing reads
  the field. Records from before one store format keep their kind's old number there.
- **Old layouts are read in place.** An open writes no manifest. The writer's first frame into a store an older
  build wrote moves its manifest to this build's format first, durably, once: the log's directory, then two syncs
  for the manifest (the frame's own then syncs no directory for it), and on a daemon that
  frame is its kernel's startup frame, so the first start after an upgrade that bumps the format pays them before
  serving. A store only read keeps its format. A build older than the store refuses it, before anything is written
  ("install the newer theseusd"). There is no rolling back: keep the newer binary, or restore a copy taken before
  the upgrade.
- **An open after a kill does not walk the index** once a checkpoint was taken (build 313): each durable commit goes
  through `index::kept`, which keeps the allocator's state with it (redb's quick repair). A durable commit without it
  (redb's `compact` is one) brings back a walk of the whole file, before serving, at the next kill; `index_repaired` in
  health's `store` phase says it was walked. A bench on a small store does not show it;
  `an_open_after_a_kill_does_not_walk_the_index` does. No open checks the index's pages against rot.
- **The open reads only the WAL's tail**, from the frame after the index's checkpoint. The rest is checked after
  serving by core's `store-verify` thread, and a corrupt frame there is refused and loud.
- **The open makes nothing durable** (theseus-ptx1): the tables' creation is a non-durable commit, and a replay
  takes no checkpoint. The WAL is the truth, so a crash before the next checkpoint only replays the tail again; the
  replayed tail counts toward the next periodic checkpoint, which the writer takes after serving. A start then pays
  only redb's own sync at its open, and a start after a crash no repair when the run made no durable commit.
- **A list read skips a refused record** (R4, theseus-15g): `read_many` and `scan` leave out a record whose read is
  refused (a corrupt frame), log it once, and count it in `StoreStats::refused_records`, which health shows. A read
  of that record alone (`get`, `latest_by_key`) is still refused. `repair.rs` takes a frame that does not check
  whole from a copy of the store, and `theseus_core::restore::repair` swaps the repaired WAL in.
- **An open cuts a bad frame in the last segment as a torn tail only past every position known synced**
  (theseus-gt12, theseus-7nfj). Two facts say a position was synced, and the larger decides:
  - the index's checkpoint, which claims only synced positions (it takes `appending` alone, and the writer indexes
    a batch only after its sync). The store's open passes it as `WalConfig::synced_to`, and a repair passes the
    checkpoint of the store it repairs (`index::checkpoint_of`, read-only);
  - **the mark** of any whole frame after the bad one: the writer stamps each frame with the last position whose
    sync had returned Ok when it wrote the frame (`Wal::synced`, advanced only by a `sync` that returned Ok), so a
    later batch's frame proves the bad one synced. It needs no index: a full replay and `theseusd restore` refuse
    by it too.

  A bad frame at or before either is refused, naming the evidence and `theseusd restore --repair`, and nothing is
  cut. Past both, the bytes cannot tell rot from a batch torn before its sync (a later frame of the batch can reach
  the disk whole, and carries the batch before's mark), so the frame is cut, with all after it, and `Recovery::cut`
  says whether a whole frame followed and how far the log was known synced; `StoreStats::cut`, health's store
  phase, and restore's report and `store.restored` row carry it. Both walks (every segment, and the tail after the
  checkpoint) decide alike. What this still cuts: rot in the log's last batch, until a checkpoint reaches it, and
  rot in an unmarked frame (an older build's) that no marked frame follows.
- **Two frame layouts, one reader** (theseus-7nfj, format 6). Frames are marked (magic `THWM`, the mark the body's
  first 8 bytes, the crc over the magic and the body) or unmarked (`THWL`, every frame before it). The writer writes
  marked frames only; a log holds unmarked ones until its segments rotate, so the reader tells them apart frame by
  frame by the magic (`wal::Layout`), and a magic that rots into the other's fails the crc. A crc-valid frame whose
  mark is not before its first position is wrong, never torn. Anything that walks frames by hand goes through
  `Layout` (`repair.rs`) or `wal::first_position` / `wal::read_frame`.
- **A checkpoint takes the store's `appending` lock alone**, so the position it claims is synced and indexed: the
  writer holds it shared from a batch's first write to its index. Don't take a checkpoint while holding that lock.
  The periodic one (every 1,000 records) runs on the writer, after it has answered the batch that crossed the
  mark, so no append's call pays it (theseus-avvb); an append that queues meanwhile waits for it, as it would
  wherever it ran. A stop's checkpoint (`checkpoint_for_close`) is durable by
  itself (theseus-8ub95): it used to count on redb's close, which never comes when a handle outlives the runtime, and
  the next start replayed from the periodic checkpoint. `leak::holders` says after the runtime drops how many
  handles are left (the daemon warns), and `leak::wait_closed(bound)` waits for the close itself: the store's state ends
  with a mark (`CloseMark`) whose drop wakes it, so the daemon waits after the runtime's drop for a thread that was
  mid-unit holding the core through an upgraded `Weak`, instead of racing it (theseus-q0re4; `tests/leak.rs`). Only a durable checkpoint advances `durable_to`. A store a stop checkpointed takes the stop's
  last checkpoint again as it closes (`WalStore`'s drop, once the writer has answered every frame), free when
  nothing came since: a frame a writer the stop never waited for appended after it is checkpointed, not replayed,
  and no writer is left by then (theseus-fts6). A store no stop checkpointed takes none at its close.
- **The terms and sums are a projection, whole only when marked** (theseus-lv2). An open with a `Projection`
  keeps each keyed record's terms (the kernel's: an execution's state, …) and numbers (the core's: a session's
  turns, tokens, and cost, added up per kind) with every append and replay. A checkpoint marks them whole under
  the projection's name; a writer with no projection (an older build, a tool) moves the checkpoint alone, and the
  next projected open leaves them to `build_terms`, after serving, never at open. Until they are whole, the store
  answers `latest_by_terms`, `count_by_terms`, and `totals` with `None`, and the reader reads every record; so do
  `terms_range` (a range of terms in term and key order, either way, from past a (term, key): a page by a term that
  sorts by time), `term_counts`, and `terms_of` (theseus-civ0, the books).
- **The shape is a projection too, whole only when marked** (theseus-vm3n.5). With every append and replay, in the
  transaction that indexes the frame, the index keeps counts (`counts`, `keycounts`, `scopecounts`, `termcounts`), a
  clock per kind (`clock`) with `bytime` (a window of time's first position), the records' tags (`tagged`,
  `pages::tags_of`), and each key's birth (`born`, `bybirth`). A checkpoint marks them whole under `SHAPE`
  (`index.shape.3`). An open that finds the mark anywhere but at the checkpoint (an older build wrote last) drops only
  these tables and still reads only the WAL's tail; `build_shape` rebuilds them after serving, a stretch at a time, and
  `recount` counts every table in one transaction. Until the build is whole, the counts walk, and a page by tag or time
  and the newest keys by birth are `None`, so their readers scan as before. The build writes with no sync, so it ends
  with a durable checkpoint of its own, which `built` keeps from being skipped as free: redb writes the build's pages
  then, after serving, and not in the next stop's close (theseus-celu.16.1). An index with no checkpoint is emptied,
  all but `verified.*`, and replayed whole. A change to what these tables hold renames the mark, never
  `MANIFEST_FORMAT`: the index is rebuilt, not read in place.
- **The history check starts at the last one's mark** (theseus-0dq): `verified.*` in the index's meta, written
  with the next checkpoint. Its frame is checked again first; a frame that no longer checks or holds other
  positions sends the check back to the log's start, which finds what is wrong.
- **The history check reads a window of a segment at a time** (theseus-mem-daemon-rest): `WINDOW_BYTES` (4 MiB),
  nothing kept. A frame the window cuts is read again whole from its start, so the most held at once
  (`History::peak_bytes`, in the `store.verify` phase's detail) is the larger of the window and the largest frame.
  A stated length that runs past the segment's end is refused without reading it. Reading a whole segment held
  64 MiB and left the daemon 155 MiB heavier for its first 15 s. Tests: `store/tests_history_window.rs`.
- **Never delete what can't be rebuilt.** An index that is not a database is moved aside as
  `index.redb.bad-<unix ms>`, under the file's lock, and rebuilt from the WAL (Item 17). A real database that fails
  another way is refused: its recovery is `theseusd restore` from the WAL directory.
- **A second opener waits** for the store's lock up to `LOCK_WAIT` (3 s), then fails.
- **redb's own cache is bounded** (`index::CACHE_BYTES`, 16 MiB; theseus-vjn7). Its default, 1 GiB, filled with
  the whole index after an import or a rebuild; a daemon idle beside builds had that memory in swap, and the store's
  close read it back page by page to free it: install #9's stop took 11.87 s. The kernel's page cache keeps the hot
  pages instead. `tests/index_memory.rs` holds the bound with a counting allocator.
- **A task gives way after a `blocking` section** (theseus-fy0i). On a worker, `block_in_place` hands the worker's
  role to another thread, and the task's poll then runs on without a worker until it yields. The runtime's drop
  waits for no such poll before it shuts the time driver down, and a timer polled after that panics ("A Tokio 1.x
  context was found, but it is being shutdown", tokio's `time/entry.rs`), which aborts a release daemon: a stop
  soon after serving did, as the learning tender's read ended and its `sleep_until` was polled. So `blocking` spends
  the task's coop budget after `f`: its next await on a tokio resource yields before touching it, and the task is
  polled again only by a worker, or dropped with the runtime. Every append, checkpoint, and contended lock wait goes
  through `blocking`; never call `block_in_place` itself. `store/tests_blocking.rs` holds a section open until the
  time driver has shut down (a canary timer fires early then), and theseus-core's tender test does it to `tend`.
- **`blocking`'s body is written once** (theseus-nsp9l.3). `blocking` only wraps the caller's closure; the work is
  `run_blocking`, which takes a `&mut dyn FnMut()`. Keep it that way: when the body was generic in each caller's
  closure, the release binary held it, with tokio's `block_in_place` and `exit_runtime`, once per caller (164 copies,
  0.7 MB). A disk wait pays one virtual call for it.

## Tests

- The crate's own tests, and `theseus-sim crash-test` (a real SIGKILL against a worker process, torn tails, a full
  disk). Use `--restarts 8`, so the stores cross checkpoints and most restarts take the tail-only path, and
  `--writers 4`, so the kills land among frames the writer commits together.
- A test holds the writer by taking `appending` for writing, as a checkpoint does: what is appended meanwhile
  queues, and goes in one batch (`the_writer_commits_every_queued_frame_with_one_sync`).
- `crates/theseus-core/tests/fixtures/store-460a35b` is a store an older binary wrote (its README says how it was
  made). Tests copy it. Never open it in place.
- `crates/theseusd/tests/versions.rs` holds the real daemon to the rules, including
  `a_clean_stop_closes_the_index_and_the_next_start_repairs_nothing`.

## Traps

- **`index_repaired: true`, or a replay, after a clean stop is a bug**: something outlived the runtime while
  holding the store. Since the open makes nothing durable, a run with no durable commit leaves no repair behind,
  so the replay is the surer sign. Keep statics and detached threads on a `Weak`.
- After `theseus shutdown` the daemon holds the store for 10 to 17 ms more (redb's close). Wait for the process to
  exit before you read the store's files.
- A kill keeps the page cache, so a crash test can't show a missing sync. Test the syncs themselves, as `restore`'s
  `Durable` does (Item 19), and as `wal`'s `a_new_segments_name_is_synced_before_its_first_frame_is_reported_durable`
  counts the directory syncs.
