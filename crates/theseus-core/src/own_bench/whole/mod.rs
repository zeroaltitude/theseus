//! `turn.replay {scope: "whole_turn"}` (own-benchmark part (c), theseus-pw1q.20):
//! the whole turn run again on another profile, tools and all, with what it
//! did beside what the original did.
//!
//! The turn is rebuilt as `first_loop` rebuilds it (`rebuild.rs`: the same
//! bytes or a refusal), then:
//!
//! - `scratch.rs`: a copy of the turn's directory as it was (`undo.rs` puts
//!   back what the session's recorded edits changed; a turn whose writes
//!   cannot be put back is refused, naming the file), in a directory of its
//!   own that is removed at the end. Nothing is written outside it.
//! - `hands.rs`: the model's calls. File and repository tools run on the copy
//!   and refuse any path outside it; `proc.run` runs in L1 over the copy
//!   (`theseus_kernel::probe_run`: its writes go to L1's own scratch and are
//!   discarded, its egress is `[sandbox] egress`, its environment is a bare
//!   `PATH` and `HOME`); every other tool returns a stub, the original turn's
//!   own recorded result for that tool when it called it, and a plain
//!   sentence otherwise. The row names each.
//! - `runloop.rs`: the loop, under `[route_bench] whole_loops|whole_seconds|
//!   whole_usd`, each call reserved and held on the day ceiling as a
//!   first-loop replay's is.
//! - `compare.rs`: the facts (the same last test run, the same paths changed,
//!   the same exit codes), in the row.
//!
//! The owner's `turn.replay` runs it, and a minted flow's A/B replay
//! (`rsi::mint`).

pub mod compare;
pub mod hands;
pub mod runloop;
pub mod scratch;
pub mod undo;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_minted;

/// The scope that runs the whole turn.
pub const WHOLE_TURN: &str = "whole_turn";
