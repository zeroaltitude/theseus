# theseus-exam

M6's memory exam (`docs/design/m6-memory.md` §2.9): items that need something from an earlier session, run through one scratch daemon per `[memory] arm`, and
scored deterministically. A tool run by hand beside `theseusd`, never by the shipped binaries.

Key modules: `item.rs` (the exam as data), `fixture.rs`, `drive.rs`, `daemon.rs`, `arms.rs`, `check.rs`, `report.rs`, `replay.rs`, `tender.rs`.

- **The arm is the daemon's config, never a turn's field**, and a cell whose recall rows name another arm is an error.
- **A daemon never lives across runs**: it indexes what it serves, and a second run would recall the first one's answers.
- **A run holds one model**: a cell answered by another stops it, and `report` refuses it.
- **The oracle's note is the core's own render.** Never format it by hand.
- **The held-out half is run once**, after every choice is made (`--half out`).
- **The replay never trusts the index with `as_of`**: a hit at or after the turn is a leak, dropped and counted.
- **A report is frozen**: `--out` refuses a file that exists.
- **Nothing is left running**: a `Daemon` stops when dropped.
- Without the embedding model's files `baseline` equals `bm25`; the report says so.
- The base config is a scratch config: what listens or reaches out (`[mcp.servers]`, telemetry) runs once per daemon.
