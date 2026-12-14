# theseus-memory

Theseus's memory science (M6), as pure logic with no I/O: every input is explicit, so each result replays from the
record. It has no dependencies.

Key modules: `science.rs`, `recall.rs`, `rerank.rs`. Read
by: theseus-core (`recall.rs`, the turn's recall step, `memory.search`, and the judge's rerank).

> **Anything goes, since 2026-11-22.** Nothing is withheld from a model request because of who is present,
> where it is, a seal, a veil or a move, and threads are not containers: no message is sent to a thread's
> own session, and `thread list` / `thread show` are the only thread commands. Where a paragraph below
> describes the gate's presence rules, seals, moves, the release card or thread commands as living, it is
> the record of what was; old records still decode. Authority (whose words a piece is) and the act gates
> (approvals, a place's tool ceiling, publishing into a shared place) are unchanged.

## What's here

- `science.rs` (step 30a): the `MemoryScience` trait (design §2.3: `gate`, `decay_sweep`, `rank`, with `id` and
  `min_score`) and `Baseline`, its answers by §2.3's table. A science names its parameter set by digest
  (`baseline@<16 hex>`), and a recall's row says it. 30a reads `id`, `min_score`, and `rank`; the memory pass (31a)
  and tiering (33) read the rest.
- `recall.rs` (step 30a): the pipeline after the index. Each candidate is dropped by the first filter that takes it,
  in this order, with its reason: `place` (the place rule: a turn in a shared place draws only on that place's own
  sessions, a private place's on any session (theseus-1is6), a session whose place cannot be read only in a
  private place, and an open request (`Place::Open`, theseus-a1wvq.7) only an open session's nodes from before its
  taint, `may_draw_at`), `injection` (first, whatever the settings: a node an injection label is on, `Asker::injected`, issue 126), `in_context`,
  `untrusted` (external text, unless `include_external`), `labeled_wrong` (the operator
  labeled it wrong or stale; 30b), `recursion` (a harness line or a recall), `arm` (a synthesis: no arm admits
  one), `threshold`;
  then the science's rank,
  and a greedy pack under the tokens and items (`budget`). A second chunk of an admitted node is `in_context`. The
  core reads each candidate's place (`TurnRunner::place_of`).
- `threads.rs` (theseus-f2g0): `ThreadLens`, what the threads do to a recall (the core builds it; `Asker.threads`).
  `judge(session, fused)`: a candidate of a held thread (sealed, or a seal proposed) is `sealed` for every asker but
  its own thread; in a threaded session (`distance`) another thread's candidate is `thread` unless its fused score is
  above `bar` of `top_fused` (the index's best), else it pays `penalty` in the pack's rank; naming the thread
  (`waived`) waives the distance and never a seal; the threads the owner linked with the asking one join `waived` (the
  core's `Board::linked_with`, theseus-98bz.11), and the seal still comes first. Reasons `sealed` and `thread` join
  `Reason::ALL`; a `thread` drop names its rule (`Reason::Thread(Cause)`, theseus-98bz.2: `thread_bar`, `thread_own`,
  `thread_entity`, and `thread_base`, which wins over the others for a node no thread claims), and `Dropped.distance`
  carries what it weighed (`own_top`, `share`, `paid`); a recall's tally counts the four as `thread` (`Reason::family`).
  `own_top` is the asking thread's best hit, in context or not, which another thread's note must beat;
  `own_top_admissible` its best not already in context, which a note no thread claims must beat instead
  (theseus-98bz.8, theseus-stwkb; the core's `[threads] own_top_admissible`, none when off). `admitted` names the
  nodes Jev's `recall_cross.v1` read as about the message's subject (theseus-98bz.10): `judge` gives them `Costs` before any rule, so the core never puts a held thread's node there.
  Tests: `tests_threads.rs` (a property over generated recalls: a sealed note is never admitted).
- `recall.rs`'s `PersonaBoost` (theseus-a8n7), in `Params.persona`: while a persona is engaged, a candidate whose session
  the core read as an imported episode of the persona's own agent ranks `boost` (1.0 to 2.0) times its score; the
  filters see the index's score, so the boost reorders and admits nothing. Tests: `tests_persona.rs`.
- `recall.rs`'s `CategoryBoost` (theseus-jrf4c), in `Params.category`: a candidate whose session shares a category with the
  asker's is worth `1 + gain * weight * (K+1)/(K+rank)`, rank from 1 among the sharers by score (K 60, the fusion's),
  `weight` the heaviest shared kind's (the core reads which). It runs after the place rule and every filter, so it
  reorders and admits nothing. Tests: `tests_category.rs`.
- `gate.rs` (issue 44, step 2; `docs/design/view-gate.md`): the gate's rule, a decision only. What is shown is the
  core's `view::gate::Admitted`; the core's `view_gate` is `check`'s one caller (its registry test says so).
  `check(pov, marks)`: unknown presence admits nothing; an unreadable place, seal or veil denies; a seal or a veil
  denies; today's `Place::may_draw_at` must hold; a piece from another place than the anchor needs `OwnerAlone`.
  `Present` is ordered widest first, so the greater of two is the narrower. Tests: its property tests (other
  places change nothing unless the owner is alone; marks only grow).
- `rerank.rs` (step 32c): the `+rerank` arm's pure half. `eligible` is what passed every filter, in the science's
  order (only it may reach Jev); `reorder` re-sorts the top 20 by Jev's probabilities (an unanswered item keeps its
  fused place; the rest follow in the fused order); `repack` runs `recall`'s filters and pack ranked by that order
  (a `Reranked` science). The core's rerank (`judge/rerank.rs`) calls all three, and since 32d a live
  rerank's turn packs again in Jev's order with `repack` too (`Memory::refill`), so the row and the request agree.
- **Retired** (2026-11-21): the research arms `+retention` (FSRS-6, 32a: `fsrs.rs`, `access.rs`, `retention.rs`),
  `+activation` (spreading activation, 32b: `activation.rs`, `activated.rs`) and `+synthesis` (31b:
  `consolidate.rs`, `science.rs`'s `WithSyntheses`), which never ran live, and the nightly writer only `+synthesis`
  read. They are in git. A stored synthesis stays readable; recall drops it (`arm`).

## Invariants

- **No I/O, no clock.** A time is an argument (`now_ms`).
- **The place filter is first, and total.** Every candidate a turn may not draw on is dropped for `place`, whatever
  else would drop it: the property tests in `recall.rs` and `rerank.rs`, and theseus-core's `tests_recall.rs` and
  `tests_rerank.rs`, hold it.

## Tests

- In each module. `recall::tests::the_place_rule_holds_for_every_pack` is the place property test over generated
  candidates; the core's `tests_recall::the_place_rule_holds_over_generated_stores` runs it through a whole core.
