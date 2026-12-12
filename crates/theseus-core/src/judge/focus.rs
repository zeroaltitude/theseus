//! FOCUS (issue 107; the owner, 2026-12-11: "we need a judgment as to what the current focus of the conversation
//! is ... maintaining focus ... switching to a new historical topic"): `focus.v1` at `inbound`, asked about every
//! person's message, **in shadow only**. Recorded, never read: no turn, pack, state or word reads its answer.
//! `docs/design/judge-focus.md`, section 6, says what it is, what it costs and what going live would need.
//!
//! - **Off the turn's path, and after the route lane.** The point's own task ([`super::inbound`]'s
//!   `judge_inbound`) starts this one with a gate it opens once the route lane's verdict has gone to the turn (or at
//!   once when the point asked no route pack). Only then is the state built and the request sent, in a request of
//!   its own at [`Urgency::Shadow`] (a call that only tries for a permit and is shed when none is free), so it can
//!   neither delay the route verdict nor take a permit a turn waits on. The turn does none of its work.
//! - **The state** is the message, HERE and EVERYWHERE read through the turn's own permit exactly as the batch's
//!   are (`JudgeService::glance_of`, `inbound::focus`), and the recent topics: the categories `onto.v1` filed those
//!   exchanges under (`item_labels::topics`), newest first, each with its id, name and age.
//! - **The record** is the judgment's own row: its answers (option ids and probabilities), its context's
//!   `focus` (the topic ids offered, how many HERE and EVERYWHERE exchanges the state held, the milliseconds the
//!   state took to build and the call to answer), and the topics as its dynamic items (ids, and each one's number).
//!   No word of the message or of any exchange is in the row; those are in the state's blob, as every pack's are.
//! - **Which messages**: a person's own message at a point that asks every inbound pack: never a task's, a
//!   brief's, a wake's, a checkpoint's, Theseus's own or a slash command, and only while the pack is not off.

use std::sync::{Arc, Weak};
use std::time::Instant;

use serde_json::json;
use theseus_judge::builders::{FocusInput, InboundInput, Input, RecentTopic, FOCUS_TOPICS};
use theseus_judge::{Ask, DecisionPoint, Judge, JudgmentSink, Mode, Outcome, Urgency};

use super::inbound::Inbound;
use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// The focus pack (issue 107), in shadow.
pub const FOCUS_PACK: &str = "focus.v1";

/// What the focus ask was built from, for its context: ids and numbers only.
struct Made {
    topics: Vec<String>,
    here: usize,
    everywhere: usize,
    build_ms: u64,
}

impl JudgeService {
    /// Whether `msg` is asked about: a person's own message, the pack on for its session.
    pub(super) fn focus_wanted(&self, msg: &Inbound) -> bool {
        #[cfg(test)]
        if !self.focus_tests.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        !msg.task
            && !msg.own
            && !msg.node_id.is_empty()
            && self.pack(FOCUS_PACK).is_some()
            && self.mode_for(FOCUS_PACK, &msg.session_id).mode != PackMode::Off
    }

    /// The focus input for `msg`: the message, HERE and EVERYWHERE as the batch reads them, and the recent topics
    /// of those exchanges, newest first.
    fn focus_input(&self, msg: &Inbound) -> (FocusInput, Vec<String>) {
        let said_at = self
            .store
            .get_node(&msg.node_id)
            .ok()
            .flatten()
            .map_or_else(theseus_protocol::now_unix_ms, |(_, n)| n.created_at_ms);
        let glance = self.glance_of(msg);
        let mut blocks = InboundInput::default();
        super::inbound::focus(&mut blocks, glance.as_ref(), said_at);
        let topics = glance
            .as_ref()
            .map(|g| self.recent_topics(g, said_at))
            .unwrap_or_default();
        let ids = topics.iter().map(|t| t.id.clone()).collect();
        let input = FocusInput {
            message: msg.text.clone(),
            place_kind: msg.place_kind.clone(),
            here: blocks.here.map(|h| *h),
            everywhere: blocks.everywhere,
            topics,
        };
        (input, ids)
    }

    /// The categories `onto.v1` filed the glance's exchanges under, newest exchange first, each once (at its
    /// newest touch), at most [`FOCUS_TOPICS`]. None without a core or an ontology.
    fn recent_topics(
        &self,
        g: &crate::view::select::glance::Glance,
        said_at: u64,
    ) -> Vec<RecentTopic> {
        let Some(core) = self.core() else {
            return Vec::new();
        };
        let Ok(o) = core.runner.ontology.snapshot(&self.store) else {
            return Vec::new();
        };
        let mut seen: Vec<(&crate::view::select::glance::Seen, bool)> = g
            .here
            .iter()
            .map(|s| (s, true))
            .chain(g.everywhere.iter().map(|s| (s, false)))
            .collect();
        seen.sort_by_key(|(s, _)| std::cmp::Reverse(s.end_ms.unwrap_or(s.start_ms)));
        let mut out: Vec<RecentTopic> = Vec::new();
        for (s, here) in seen {
            let ids = crate::item_labels::topics(&self.store, &o, &s.turn_id).unwrap_or_default();
            for id in ids {
                if out.len() >= FOCUS_TOPICS || out.iter().any(|t| t.id == id) {
                    continue;
                }
                let name = o
                    .categories()
                    .find(|c| c.id.as_str() == id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                out.push(RecentTopic {
                    id,
                    name,
                    minutes_ago: said_at.saturating_sub(s.end_ms.unwrap_or(s.start_ms)) / 60_000,
                    here,
                });
            }
        }
        out
    }

    /// The blocking half: the state, its blob staged for the sink, and the reservation. `None`: nothing to send.
    fn prepare_focus(
        &self,
        msg: &Inbound,
        id: String,
        today: &str,
    ) -> Option<(
        Arc<super::Built>,
        Ask,
        theseus_judge::price::Micros,
        super::Beside,
    )> {
        let pack = self.pack(FOCUS_PACK)?;
        let t0 = Instant::now();
        let (input, topics) = self.focus_input(msg);
        let (here, everywhere) = (
            input.here.as_ref().map_or(0, |h| h.lines.len()),
            input.everywhere.len(),
        );
        let scrub = ScrubWith(self.scrubber.clone());
        let state = theseus_judge::prepare(&pack, &Input::Focus(input), &scrub).ok()?;
        let made = Made {
            topics,
            here,
            everywhere,
            build_ms: t0.elapsed().as_millis() as u64,
        };
        let blob = self.stage_blob(state.state.json.as_bytes());
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let mut context = json!({
            "session": msg.session_id, "execution": msg.execution_id, "turn": msg.turn_id,
            "node": msg.node_id, "baseline": "none", "place_kind": msg.place_kind,
            "blob": blob, "on_path_ms": 0, "class": super::inbound::class(msg.task),
            "focus": {
                "topics": made.topics, "here": made.here, "everywhere": made.everywhere,
                "build_ms": made.build_ms,
            },
        });
        // Shadow, whatever the ladder says: nothing reads this answer, and going live is a new issue.
        let _ = self.ask_mode(FOCUS_PACK, &mut context);
        let mut ask = Ask::new(pack, &state, Mode::Shadow, context);
        ask.id = Some(id);
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        let beside = self.reserve_beside(today, need, spend::Class::of(ask.mode))?;
        Some((built, ask, need, beside))
    }
}

/// The gate a point opens once its route lane has answered, and the focus task started behind it: `None` when
/// `msg` is not asked about ([`JudgeService::focus_wanted`]). Started from the point's own task, never the turn's.
pub(super) fn start(
    svc: &JudgeService,
    me: &Weak<JudgeService>,
    msg: &Inbound,
) -> Option<tokio::sync::oneshot::Sender<()>> {
    if !svc.focus_wanted(msg) {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(judge_focus(me.clone(), msg.clone(), rx));
    Some(tx)
}

/// The route lane has answered (or there was none): the focus task may go.
pub(super) fn open(gate: &mut Option<tokio::sync::oneshot::Sender<()>>) {
    if let Some(g) = gate.take() {
        let _ = g.send(());
    }
}

/// The focus ask of one message, in its own task: it waits for `gate` (the route lane answered, or the point asked
/// no route pack), then builds its state and asks in a request of its own; a gate dropped unopened asks nothing. The service is held only around the
/// blocking half, never across the call.
pub(super) async fn judge_focus(
    me: Weak<JudgeService>,
    msg: Inbound,
    gate: tokio::sync::oneshot::Receiver<()>,
) {
    // Only once the route lane has answered. A gate dropped unopened (the point sent nothing: its budget paused,
    // its state not built) asks nothing either, so the focus ask can never go ahead of a route verdict.
    if gate.await.is_err() {
        return;
    }
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let id = theseus_judge::judge::new_id();
    let day = today.clone();
    let prepared = tokio::task::spawn_blocking(move || svc.prepare_focus(&msg, id, &day))
        .await
        .ok()
        .flatten();
    let Some((built, ask, need, beside)) = prepared else {
        return;
    };
    let wrote = beside.spawn(&me);
    let t0 = Instant::now();
    let mut judgments = built
        .judge
        .inner()
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency: Urgency::Shadow,
        })
        .await;
    let call_ms = t0.elapsed().as_millis() as u64;
    for j in &mut judgments {
        if let Some(f) = j.context.get_mut("focus").and_then(|f| f.as_object_mut()) {
            f.insert("call_ms".into(), json!(call_ms));
        }
        built.judge.sink().record(j);
    }
    if let Some(w) = wrote {
        let _ = w.await;
    }
    let Some(svc) = me.upgrade() else { return };
    for j in &judgments {
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        svc.budget.settle(&today, need, spent, called, failed);
    }
}
