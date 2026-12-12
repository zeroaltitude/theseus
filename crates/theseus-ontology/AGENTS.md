# theseus-ontology

The ontology's pure types (spec §4.1a; M4 §2.8): the kinds table and its validation (`kind.rs`), categories
(`category.rs`), people and personas (`person.rs`, `persona.rs`), guidance, memberships (`members.rs`), merges and
renames (`merge.rs`, `renamed.rs`), the sweep (`sweep.rs`), and the compile walk's composition (`compose.rs`).

- **Pure: no store, no labels, no policy, no clock of its own.** `theseus-core` keeps the records (META keys, frames)
  and runs the walk; a store or I/O dependency here is a design change, not a fix.
- **Tests sit beside the code** (`tests_*.rs`), and run through `scripts/routine-test.sh -p theseus-ontology`.
- **Invented names only** in fixtures and tests: the repository is public.
- Design: `docs/design/m4-boundaries.md` (the first slice), `docs/design/jev-ontology-growth.md`,
  `docs/design/ontology-members-on-demand.md`.
