//! A past turn replayed by hand (theseus-pw1q.12): its first request rebuilt
//! byte for byte and sent to another profile (`turn.replay`), and the two
//! replies shown side by side. Nothing judges them.
//!
//! - `rebuild.rs`: the first request, from the compilation, the system
//!   blocks the blobs hold by digest, the tools by the manifest's digest, and
//!   the nodes before the answer. It is rebuilt only when it is the same
//!   bytes: its digest equals the one the answer recorded
//!   (`request_digest`); otherwise the replay is refused and says which part
//!   it could not rebuild. It never guesses.
//! - `replay.rs`: `turn.replay`. It writes a `turn.replayed` row and nothing
//!   else: no node, no session, no execution.
//! - `whole/`: part (c), `turn.replay {scope: "whole_turn"}` (theseus-pw1q.20):
//!   the whole turn run again with its tools on a scratch copy of its directory
//!   (`scratch.rs`, `undo.rs`), the programs in L1 and the owner-facing tools
//!   stubbed (`hands.rs`), under caps (`runloop.rs`), compared by its facts
//!   (`compare.rs`). A minted flow's A/B replay runs on it too (`rsi::mint`).
//!
//! A yardstick, not a self-change: nothing here moves routing.

pub mod rebuild;
pub mod replay;
pub mod whole;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_view;
#[cfg(test)]
mod tests_view_front;
#[cfg(test)]
mod tests_view_import;
#[cfg(test)]
mod tests_view_provider;
#[cfg(test)]
mod tests_view_refused;
#[cfg(test)]
mod tests_view_routed;

#[cfg(test)]
use crate::ledger::LedgerRow;
#[cfg(test)]
use crate::rpc::Core;

/// The most a replay's reply may take: a comparison reads a reply, not a
/// session's whole output, and the cap bounds what a replay can cost.
pub const REPLAY_MAX_TOKENS: u32 = 8_192;

/// The `turn.replayed` row's `by` for the owner's own replay.
pub const BY_OWNER: &str = "owner";

#[cfg(test)]
impl Core {
    /// The ledger's rows of `kind` since `since_ms`, oldest first.
    pub(crate) fn rows_since(
        &self,
        kind: theseus_protocol::LedgerKind,
        since_ms: u64,
    ) -> anyhow::Result<Vec<LedgerRow>> {
        self.ledger_rows(kind, None, Some(since_ms), None)
    }
}

/// A word for an effort, as a profile's config writes it.
pub fn effort_word(e: crate::config::Effort) -> String {
    serde_json::to_value(e)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// An effort from its word.
pub fn parse_effort(s: &str) -> Option<crate::config::Effort> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}
