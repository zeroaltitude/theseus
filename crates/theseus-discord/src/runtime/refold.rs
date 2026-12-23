//! A place whose daemon restarted reads its renderer's held turns back from
//! the session's nodes, when an event first names a turn the renderer never saw
//! start (issue 8). The fold is `Renderer::rebuild` (`render/refold.rs`); this is
//! when it is asked for, and what the lane is told after it. A turn older than
//! those it holds is read back alone, when its fold is pressed (issue 153).

use theseus_protocol::{
    method, Event as CoreEvent, LedgerEntry, LedgerKind, LedgerTailParams, LedgerTailResult,
};

use super::{LaneMsg, Place, Shared};
use crate::render::Renderer;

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

    /// Turn `turn` alone, read back from its nodes: one older than the turns
    /// the renderer holds, whose fold (`message`) is pressed. A place's
    /// earlier conversation's (`/new`) is found by the row its end wrote.
    pub(super) async fn one_turn(&self, turn: &str, message: u64) -> Renderer {
        let mut r = self.shared.renderer();
        r.read_turns(vec![turn], &self.shared.nodes(&self.session_id));
        if !r.knows(turn) {
            if let Some(session) = self.shared.turn_session(turn, message).await {
                r.read_turns(vec![turn], &self.shared.nodes(&session));
            }
        }
        r
    }
}

/// How long before a Discord message its rows may say they were written: the
/// two clocks differ.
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

    /// The session whose turn `turn` was, from the row its end wrote, looked
    /// for from when its fold, `message`, was made.
    async fn turn_session(&self, turn: &str, message: u64) -> Option<String> {
        let this = |r: &LedgerEntry| r.turn_id.as_deref() == Some(turn);
        // It ended after its fold was made, however long after.
        let from = around(message).0;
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
