# theseus-index

The index tender (M6): a child of the daemon that follows the WAL read-only into BM25, exact entities and vectors, and answers on
`<state>/index/sock`. An installed binary of its own, which `theseusd` starts after serving (the core's `tender.rs`).

Key modules: `tender.rs`, `engine.rs`, `vectors.rs` and `vectors/`, `server.rs`, `extract.rs`, `priority.rs`, `ahead.rs`, `gate.rs`. The vector files are in
`docs/design/index-vector-files.md` and `docs/design/index-hot-cold.md`.

- **It reads the WAL and the blobs and writes neither.** What it holds can always be built again.
- **A person waits for a query, never for the backfill.** Ingest and embedding run niced; the socket's threads keep the daemon's priority, and a
  query embeds in a pool of its own (`ahead::install`). Embedding in rayon's global pool queues it behind the backfill.
- **A thread cannot take back a priority**: never lower one that will answer a query, or start one from a lowered thread.
- **The embedding thread is not in `SCHED_IDLE`**: it loads the model a waiting query needs.
- **Its memory does not grow with the store.** The big tables are mapped files, a start reads columns and never the stored text, and the
  weights are mapped and copied a window at a time. A list of every node held for a moment leaves its pages for hours.
- **The status never waits on the embedding work** (`try_read`, a lane of its own): health asks for it, and must say "busy", not time out.
- **A frame that checks but is wrong is skipped and counted**, never stalled on: one bad frame once stopped the index for good.
- **A node written again with nothing to index leaves the index**, inside one batch too, where `engine.holds` cannot see it yet.
- **A file's read text is found by its digest**, and a blob that does not hash to its name is left out and counted.
- Compute stays f32 (the owner's decision); the int8 cut only chooses what is looked at again.
