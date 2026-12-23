//! A place whose daemon restarted reads its renderer's held turns back from
//! the session's nodes, when an event first names a turn the renderer never saw
//! start (issue 8). The fold is `Renderer::rebuild` (`render/refold.rs`); this is
//! when it is asked for, and what the lane is told after it. A turn older than
//! those it holds is read back alone, when its fold is pressed (issue 153).

use theseus_protocol::{
    method, Event as CoreEvent, LedgerEntry, LedgerKind, LedgerTailParams, LedgerTailResult,
};

use super::{LaneMsg, Place, Shared};

impl Place {
    /// Before an event is read: if it names a turn, or a call, this place's
    /// renderer has no line for, and the held turns were never read back, read
    /// them back now and tell the lane which turns it keeps whole.
    pub(super) fn rebuild_held(&mut self, e: &CoreEvent) {
        if matches!(e, CoreEvent::TurnStarted(_)) || !self.renderer.needs_rebuild(e) {
            return;
        }
        self.read_back();
    }

    /// Read the held turns back from the session's nodes, once (a press on
    /// a fold of a turn this place has not seen since it started asks too,
    /// `runtime/fold.rs`), and tell the lane which turns it keeps whole.
    pub(super) fn read_back(&mut self) {
        let nodes = self.shared.nodes(&self.session_id);
        self.renderer.rebuild(&nodes);
        let held = self.renderer.held();
        self.view.hold(&held);
        let _ = self.lane.send(LaneMsg::Held(held));
    }

    /// Read turn `turn` back alone from its nodes: one older than the turns the
    /// renderer holds, whose fold is pressed. It is held as they are, so a
    /// rebind or an outage's end writes its fold again as any other, until the
    /// place's next turn starts. A place's earlier conversation's (`/new`) is
    /// found by the row its end wrote.
    pub(super) async fn read_old(&mut self, turn: &str) {
        self.renderer
            .read_old(turn, &self.shared.nodes(&self.session_id));
        if !self.renderer.knows(turn) {
            if let Some(session) = self.shared.turn_session(turn).await {
                self.renderer.read_old(turn, &self.shared.nodes(&session));
            }
        }
        let held = self.renderer.held();
        self.view.hold(&held);
        let _ = self.lane.send(LaneMsg::Held(held));
    }
}

/// How far from a Discord message's own time its rows may say they were
/// written: the two clocks differ.
const SKEW_MS: u64 = 10 * 60_000;

/// The pages of rows read at most, a thousand each.
const PAGES: usize = 20;

/// When Discord made message `id`, in unix ms, `SKEW_MS` either side; all time
/// for an id that names a time yet to come, which is no time to look at.
pub(crate) fn around(id: u64) -> (u64, Option<u64>) {
    const DISCORD_EPOCH: u64 = 1_420_070_400_000;
    let at = (id >> 22) + DISCORD_EPOCH;
    match at > theseus_protocol::now_unix_ms() {
        true => (0, None),
        false => (at - SKEW_MS, Some(at + SKEW_MS)),
    }
}

/// When turn `turn` began, by its id (`turn_<uuid v7>`), in unix ms; the
/// start of time for an id that does not say.
fn began(turn: &str) -> u64 {
    let hex = turn.strip_prefix("turn_").and_then(|t| t.get(..12));
    hex.and_then(|h| u64::from_str_radix(h, 16).ok())
        .filter(|at| *at <= theseus_protocol::now_unix_ms())
        .unwrap_or(0)
}

impl Shared {
    /// A session's nodes; none when they could not be read.
    pub(super) fn nodes(&self, session: &str) -> Vec<(u64, theseus_core::node::Node)> {
        match self.core.store.session_nodes(session) {
            Ok(nodes) => nodes,
            Err(err) => {
                tracing::warn!(session, error = %format!("{err:#}"), "the held turns were not read back from the session");
                Vec::new()
            }
        }
    }

    /// The session whose turn `turn` was, from the row its end wrote.
    async fn turn_session(&self, turn: &str) -> Option<String> {
        let this = |r: &LedgerEntry| r.turn_id.as_deref() == Some(turn);
        // It ended after it began; its fold may be made long after both, by
        // a reply that waited out an outage.
        let from = began(turn);
        let rows = self.rows_from(LedgerKind::TurnEnded, from, None, this);
        rows.await.into_iter().find(this)?.session_id
    }

    /// The rows of `kind` written from `from` to `to` (unix ms), oldest first,
    /// a page at a time until one `ends` it; what was read, when a page could
    /// not be.
    pub(crate) async fn rows_from(
        &self,
        kind: LedgerKind,
        from: u64,
        to: Option<u64>,
        ends: impl Fn(&LedgerEntry) -> bool,
    ) -> Vec<LedgerEntry> {
        let mut out: Vec<LedgerEntry> = Vec::new();
        let mut after = Some(0);
        for _ in 0..PAGES {
            if after.is_none() || out.iter().any(&ends) {
                break;
            }
            let ask = LedgerTailParams {
                n: Some(1000),
                kind: Some(kind.as_str().into()),
                after,
                since_ms: Some(from),
                until_ms: to,
                ..Default::default()
            };
            let page = self
                .rpc
                .call::<_, LedgerTailResult>(method::LEDGER_TAIL, ask)
                .await;
            match page {
                Ok(r) => {
                    after = r.next;
                    out.extend(r.rows);
                }
                Err(e) => {
                    tracing::warn!(kind = kind.as_str(), error = %e.message, "the rows of an old turn were not read back");
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turns_id_says_when_it_began() {
        let id = theseus_core::new_id("turn");
        let now = theseus_protocol::now_unix_ms();
        assert!(now - began(&id) < 60_000, "{id}");
        assert_eq!(began("turn_reef"), 0);
        assert_eq!(began("turn_ffffffffffff7099a259d600705afe7c"), 0, "not yet");
    }

    #[test]
    fn a_messages_id_says_when_its_rows_were_written() {
        // Discord's own example: 2016-04-30 11:18:25.796 UTC.
        let (from, to) = around(175_928_847_299_117_063);
        assert_eq!(from + SKEW_MS, 1_462_015_105_796);
        assert_eq!(to, Some(from + 2 * SKEW_MS));
        assert_eq!(around(u64::MAX), (0, None), "a time to come");
    }
}
