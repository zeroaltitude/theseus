# theseus-judge

Jev, the typed judgments (spec §3.7, M5): the client (`client.rs`), the three bands (`band.rs`), batching
(`batch.rs`), the circuit breaker (`breaker.rs`), the builders that turn a turn's facts into a question's state
(`builders/`), the learning and rollback rules (`learn.rs`), replay and proof (`replay.rs`, `prove.rs`,
`probe_replay.rs`), and the packs (`packs/`). The core decides what a judgment does: `crates/theseus-core/src/judge/`
names which pack each root asks and how live it is.

## Packs are versioned data

- **A pack version is one TOML file**, `packs/<id>.v<N>.toml`, embedded by `pack::EMBEDDED`. The loader's rules (every
  Choice has a no-match option, a question of four words or more ending in `?`, no math or counting asked of the model,
  well-formed thresholds, a pinned model, rollback rules for a live action) are in `pack.rs`'s header, each held by a
  test.
- **A shipped version is never edited in place.** Any change (wording, criteria, thresholds, builder, model) is a new
  version. The old one stays embedded byte for byte while its judgments may be replayed, or moves to `packs/retired/`
  (`pack::RETIRED`), whose stored judgments are still read. Retired versions are recorded in
  `docs/design/retired-judge-questions.md`.
- **A new version goes live on landing** (the owner, 2026-11-14). The core names it in `judge::WIRED` and in its root's
  constant (`inbound::ROUTE_PACK`, `inbound::CLASSIFY_PACK`, a root's `PACK`), and adopts it in
  `judge::ladder::adopt::ADOPTED` so a day-counted rule starts its own count. Nothing is asked beside it to
  compare (issue 176): a version is measured before it lands, on labelled cases and by a replay.
- **Every place that names the old version** must name the new one: `git grep -n '<id>.v<N>'` lists them (a route
  version touches about forty files: the core's tests, the bench config, the cockpit's explainers, the config template).
  The commit that brought `route.v15` (issue 101) is a worked example.
- **Goldens** (`fixtures/golden/<id>.v<N>.request.json`, the state files beside them) are regenerated, never
  hand-edited: this crate's switch is `UPDATE_GOLDEN=1` (exactly `1`; `tests.rs`), not the `THESEUS_GOLDEN=write`
  of other crates, e.g. `UPDATE_GOLDEN=1 scripts/routine-test.sh -p theseus-judge --lib -E
  'test(each_pack_asks_its_golden_request)'`, then once more without it. The review checks that only the intended
  lines moved.
- **Measure before and after.** A pack with labelled cases (`route_cases.rs`, `*.cases.toml`) is measured on them, and
  the numbers go in the issue and the design note. A run that calls a model has a spend cap, and the owner's yes for
  the spend. The sealed holdout sets are the sealed scorer's alone.
- **The router never names a GPT model.** No route pack option and no `routing::model::OPTIONS` row may, and a
  standing test holds that.
- **Every version is also a record in the store** (issue 118, `docs/design/judge-rubrics.md`): theseus-core's
  `judge::rubrics` seeds a `rubric.version` row for each embedded, retired and learned version after serving, so a
  retired file's text is carried in `pack::RETIRED_TEXTS` (recorded and read, never run). A version added or retired
  here needs nothing more: the next start records it.
- **No organisation's or person's name in a pack**: the pack tests (`tests_pack.rs`) sweep `packs/` for them.

The process around a pack change is `docs/working-agreement.md` §10.
