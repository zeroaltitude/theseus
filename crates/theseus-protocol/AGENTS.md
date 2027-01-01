# theseus-protocol

The wire types (spec §3.18): JSON-RPC 2.0 over newline-delimited JSON. Types and pure words only: no runtime, no I/O, no clock.
Every client and the core read it, and the cockpit's TypeScript is generated from it.

Key modules: `names.rs` (the `method` and `notify` tables), `lib.rs` (`error_code`), `events.rs`, `push.rs` and `work.rs` (what a
surface shows of an execution and of work), `notices.rs` (who is told what), `gate.rs`, `ledger.rs`, `ts.rs`. A subject has a file.

## Rules

- **One definition per wire shape.** Senders build the typed struct; nothing sends `json!` for a shape this crate defines, and
  nothing reads one back by string keys.
- **Old rows and older peers still decode.** A new field is optional, with serde's default, absent from the bytes when unset, and
  `#[ts(optional)]`. A required one breaks every stored row and the open cockpit page.
- **A gate record, a stored float and a ledger kind keep their bytes.** Renaming a kind is a store version change: a row stores the
  name.
- **A new method** goes into `method` with its arm in `crates/theseus-core/src/rpc/server.rs`; **a new notification** into `notify` and
  `events!` with its sender, on the same commit. core's `tests_registry` names what is missing.
- **The generated TypeScript is part of the change**: any test run here rewrites `cockpit/src/protocol.gen/`. `git add` it, or the
  gate fails. A `serde_json::Value` field names its type with `#[ts(type = "...")]`.
- **One wording a thing, here**: a question's answers (`answer_options`), a verdict, a cost, a receipt, a state's label. A surface
  that words its own drifts, and the owner reads two truths.
- **What needs him is `attention_of`**, first match wins, and nothing is `needs_you` that has no answer (`work/waiting.rs`).
- **No clock**: the caller passes the time and how to write it.
- **A panel's rule is `work/panel.rs`**, mirrored by `cockpit/src/lib/panel.ts` on one fixture, `tests/fixtures/panel_groups.json`: a new
  case goes in the fixture. Never parse a title in a surface, and never fold over anything that waits for the owner.
- **The table of kinds is `work/kinds.rs`**: word, shape, colour and signs for every surface.
- **The CLI's names may change; the wire's do not.** A folded command calls the method it always called.

## Tests and traps

- `tests/wire.rs` compares each shape with its fixture, byte for byte. `THESEUS_GOLDEN=write` rewrites them: read the diff, since a
  fixture rewritten to pass hides exactly the change it exists to catch.
- ts-rs can't flatten an optional struct: give the outer struct optional fields.
- Stored floats re-parse one ULP off without serde_json's `float_roundtrip`, so a re-encoded node can differ from its bytes.
- New types go in a module of their own, never in `lib.rs`: it once stood three lines under its ceiling.
