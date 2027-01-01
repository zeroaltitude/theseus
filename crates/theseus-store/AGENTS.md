# theseus-store

The keel (spec §6): an append-only WAL of checksummed atomic frames, which is the truth, and a redb index rebuilt from it. Read by
theseus-kernel, theseus-core, theseusd, theseus-sim, theseus-exam, theseus-follow and theseus-index.

Key modules: `wal.rs`, `index.rs`, `record.rs`, `store.rs` (the `Store` contract, the writer thread, `MANIFEST_FORMAT`), `chain.rs`
and `chain_walk.rs` (the ledger's hash chain), `repair.rs`, `pressure.rs` (a background pass waits while the machine is busy).

## Writing

- **One writer.** Every append goes through the `store-writer` thread and waits in `blocking`. Never append from that thread, nor
  while you hold `appending`: it would wait for itself.
- **The answer comes before the sync** (the owner's call): a frame is in the index when its append returns, and durable once a
  sync has returned Ok. A caller that may not go on before its frame is on disk waits by `WalStore::durable`.
- **A sync that fails takes its frames with it**: the segment is cut back and nothing later claims them. A retry of fsync that
  says Ok proves nothing, and a caller answered `Err` never appends the row again: it may come back at the open.
- **A new segment's name is synced (its directory) before its first frame is reported durable.**
- **The ledger chain is computed only in the writer**, over the payload as given, never re-serialized: another serde version would
  break every link. Never write a row's `chain` by hand.
- **A META key ends by `NewRecord::delete_meta`**, a tombstone, never by an empty value a reader must know of.

## The version rule

- **Any new field in a stored record, or changed encoding, bumps `MANIFEST_FORMAT`**, lands with a reader for the old layout, and
  adds a sample to theseus-core's `tests_layouts`. An older binary must refuse the newer store, not read it wrong.
- **Old layouts are read in place**, and the header's schema field is frozen: nothing reads it.

## Opening

- **The open makes nothing durable and reads only the WAL's tail** after the index's checkpoint: a start waits on it. The rest
  is checked after serving.
- **Every durable index commit goes through `index::kept`**: one without it brings back a walk of the whole file, before
  serving, at the next kill.
- **A bad frame is cut as a torn tail only past every position known synced.** At or before one it is refused, and nothing is
  cut: that is rot, and cutting loses the record.
- **Never delete what can't be rebuilt**: an index that is not a database is moved aside. A real one that fails is refused.
- **A list read skips a refused record and counts it**; a read of that record alone is refused.

## The index

- **Never take a checkpoint while holding `appending`.** The position it claims must be synced and indexed.
- **Terms, sums and the shape are projections, whole only when a checkpoint marked them**: a reader must handle "not built yet".
- **redb's cache stays bounded** (`index::CACHE_BYTES`): at its default a stop took 12 seconds.

## `blocking`

- **A task gives way after a `blocking` section**: polled on without a worker, a timer panics at the runtime's end, and a panic is
  an abort. Call `blocking`, never `block_in_place`.
- **`blocking` only wraps; the work is `run_blocking`**: a generic body was in the binary 164 times.

## Tests and traps

- `theseus-sim crash-test` with `--restarts 8 --writers 4` crosses checkpoints. A kill keeps the page cache, so it cannot show a
  missing sync: test the syncs themselves.
- `crates/theseus-core/tests/fixtures/store-460a35b` is a store an older binary wrote. Copy it, never open it in place.
- **`index_repaired: true`, or a replay, after a clean stop is a bug**: something outlived the runtime holding the store.
- After `theseus shutdown` the store is held some milliseconds more, and a second opener waits `LOCK_WAIT` (3 s): wait for the
  process to exit before you read its files.
