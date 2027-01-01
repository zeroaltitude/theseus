//! A conversation's wake turn (issue 79, line 3). No person's message opens it, so until this step it ran
//! unjudged on the profile its conversation last ran on, and compiled the conversation's whole working
//! context: on 2026-12-05 a wake whose work was one short command paid $0.85 for its first call, the whole
//! window (106k tokens) written to the cache again on the largest model. Now:
//!
//! - **It is routed as a message is** ([`TurnRunner::wake_point`]). Once the wake's line is written, the route
//!   pack (and the effort and the work beside it, as for a task's brief) judges that line in the mode the turn
//!   gives it, its verdict waited for beside the first compile, and `decide_route` moves the turn as it moves a
//!   message's (the data rule, the cache hold, the floor), with its `route.decided` row, and **for itself alone**: where it
//!   went never stands for the next message (`floored`, build 325). A hold or another pin of the owner's keeps the pack from being asked (`route_mode`), so a held
//!   conversation's wake runs on the hold and says so. Not `classify`, the split or the other inbound packs: the
//!   line is the harness's, no person's ask.
//! - **It starts from what its note needs** ([`opening`]). Its first view holds slot G, the window and the
//!   ladder, to [`WAKE_HERE_TOKENS`]: the wake's line and the words of the newest exchanges (the floor, never
//!   cut) are laid, and older words, folds and tool results give way first, each to its line and handle, so the
//!   model reads further by its tools when the note needs more. The room is the view's own (`view_step::room`):
//!   what slot G gives up goes to the ceiling, so the floor never fails to fit, and a request still over its
//!   budget makes room from there as any does. The view's record keeps the room it started from.
//!
//! **Which turns** ([`Turn::wake_opened`]): a continuation that took a wake, in a conversation. Not a task's
//! (its view is its brief and its state, never a place's window, and its model is its brief's and its
//! checkpoints'), and not a promise wake (issue 73's, which sends the turn back to work it promised, on the
//! model that was doing it, with what it had read). A turn a message opened is the message's: a wake it took
//! first comes before the message, as it always has.

use super::*;
use crate::config::PackMode;
use crate::judge::inbound::{author_of, place_kind, Inbound, PersonaCtx};
use crate::view::record::Room;

/// Slot G's allowance, in tokens, a conversation's wake turn starts its first view from (the whole allowance
/// is `view::budget::HERE_ALLOWANCE`, 150,000). The topic block's own cap (`view::budget::TOPIC_MAX_TOKENS`):
/// about what the floor's three exchanges say in a conversation of the owner's, so a wake reads the newest
/// exchanges' words and a little more, and the tool traffic of the window, which was most of the 2026-12-05
/// wake's 106k tokens, is laid as its lines. A floor larger than this stands over it (it is never cut).
pub(crate) const WAKE_HERE_TOKENS: u64 = 8_000;

impl Turn<'_> {
    /// No person's message opened the turn, in a conversation: a wake, a report, an answer to a card.
    pub(super) fn unasked(&self) -> bool {
        self.continuation && self.tc.task.is_none()
    }

    /// The turn is a conversation's wake turn: a continuation that took a wake, not a task's, not a promise
    /// wake's (the module comment).
    pub(super) fn wake_opened(&self) -> bool {
        self.continuation
            && self.wake_node.is_some()
            && self.tc.task.is_none()
            && self.promise.run() == 0
    }
}

/// The room a turn's first view starts from: a conversation's wake turn's slot G held to
/// [`WAKE_HERE_TOKENS`], every other turn's the whole allowance.
pub(super) fn opening(t: &Turn<'_>) -> Room {
    match t.wake_opened() {
        true => Room {
            here: Some(WAKE_HERE_TOKENS),
            ..Room::default()
        },
        false => Room::default(),
    }
}

impl TurnRunner {
    /// A conversation's wake turn, its wake's line on the record, asks the route pack about that line, as a
    /// message's turn asks about the message; the verdict's channel is kept for the first compile. The judge
    /// off, or `route.v1` off, and nothing is asked.
    pub(super) fn wake_point(&self, t: &mut Turn<'_>) {
        if !t.wake_opened() || !self.judge.config().enabled {
            return;
        }
        let (sid, class) = (t.tc.session_id, t.tc.class);
        // Off under a hold or another pin of the owner's: nothing is asked, the turn stays where the owner put it,
        // and its row says so.
        let route = self.route_mode(t.target, sid);
        if route == PackMode::Off && t.target.chosen.is_none() {
            return;
        }
        let Some((node_id, text)) = t.wake_node.clone() else {
            return;
        };
        let place = self.outbox.try_target(sid).ok().flatten();
        let breaker_open = self.judge.breaker_open();
        let wait = self.judge.at_wake(
            &mut t.trace,
            Inbound {
                session_id: sid.into(),
                execution_id: t.tc.execution_id.into(),
                turn_id: t.tc.turn_id.into(),
                node_id,
                text,
                place_kind: place_kind(place.as_deref(), "harness", class),
                author: author_of(class).into(),
                kernel: self.kernel.clone(),
                route,
                helpers: false,
                placed: false,
                joined: false,
                task: false,
                own: false,
                persona: PersonaCtx::default(),
                todo: false,
                data_names: self.cfg.privacy.data_names(),
                attachments: Vec::new(),
            },
        );
        Self::route_asked(t, wait, route, false, breaker_open);
    }
}
