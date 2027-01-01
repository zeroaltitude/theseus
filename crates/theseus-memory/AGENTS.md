# theseus-memory

Theseus's memory science (M6) as pure logic: filters, ranking, the pack, the rerank's order. Every input is explicit, so each result replays from
the record. Read by theseus-core (`recall.rs`, `turn/recall_step.rs`, `judge/rerank.rs`) and theseus-exam.

Key modules: `science.rs`, `recall.rs`, `rerank.rs`, `gate.rs`, `floor.rs`.

- **No I/O, no clock, no dependencies.** A time is an argument.
- **No candidate is dropped for its place, a seal or who is present.** It carries its place for its heading.
- **A boost runs after every filter**: it reorders and admits nothing.
- **Only what passed every filter may reach Jev** (`rerank::eligible`); an unanswered item keeps its place.
- **A parameter set is named by its digest, and a recall's row says it**: a changed number without a new name makes two recalls incomparable.
- **A dropped candidate has its reason**, the first filter that took it: the explorer and the exam read it.
