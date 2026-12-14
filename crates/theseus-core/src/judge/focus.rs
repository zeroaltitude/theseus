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
//! - **Read by the route since issue 115** (the owner, 2026-12-12: the route judgment knows what is in focus given
//!   the last thing said). When the acting route pack reads the focus marks ([`route_reads`], route.v16) and the
//!   turn asks it the model (no pin), the focus ask goes FIRST, on the turn's path, and the route lane waits for its
//!   answer at most [`FOCUS_WAIT`]. The answer marks each exchange the route state shows `in focus` or `background`
//!   (`theseus_judge::builders::focus_marks`, through [`topics_of`]); an unsure, unclear, late or missing answer
//!   leaves the route state as it was. The focus row then says how long the turn waited for it (`on_path_ms`) and
//!   whether it came too late (`late`), and the route row's context says what it read (`focus`). Otherwise (a pin,
//!   a route pack that reads no marks) the ask stays in shadow after the route lane, as above.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_judge::builders::{FocusInput, InboundInput, Input, RecentTopic, FOCUS_TOPICS};
use theseus_judge::{Ask, DecisionPoint, Judge, JudgmentSink, Mode, Outcome, Urgency};

use super::inbound::Inbound;
use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// The focus pack (issue 107), in shadow; read by the route since issue 115.
pub const FOCUS_PACK: &str = "focus.v1";

/// The longest the focus answer may hold a turn's route lane (issue 115): about the 95th percentile of the route
/// lane's own answer time (703 ms over the 620 newest route decisions of 2026-12-12; p50 142, p90 482). Past it the
/// route is asked without marks, as before, and the focus answer is still recorded, said to be late.
pub const FOCUS_WAIT: Duration = Duration::from_millis(700);

/// Whether `pack` reads the focus marks (issue 115): route.v16 and later.
pub fn route_reads(pack: &theseus_judge::Pack) -> bool {
    pack.id == "route" && pack.version >= 16
}

/// What the route reads of a focus answer (issue 115): its `focus` choice, whether it reached the question's
/// confirm bar, and the topic `resumed` named at its own bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub focus: String,
    pub sure: bool,
    pub resumed: Option<String>,
}

impl Read {
    /// The read of a focus judgment, when it was answered.
    pub fn of(j: &theseus_judge::Judgment) -> Option<Read> {
        let reached = |a: &theseus_judge::judge::AnswerRecord| {
            matches!(
                a.band.band,
                theseus_judge::Band::Act | theseus_judge::Band::Confirm
            )
        };
        let choice = |a: &theseus_judge::judge::AnswerRecord| match &a.answer {
            theseus_judge::Answer::Choice { choice, .. } => Some(choice.clone()),
            _ => None,
        };
        let f = j.answer("focus")?;
        let resumed = j
            .answer("resumed")
            .filter(|a| reached(a))
            .and_then(choice)
            .filter(|c| c != "none_listed");
        Some(Read {
            focus: choice(f)?,
            sure: reached(f),
            resumed,
        })
    }

    /// The marks this read gives the exchanges of `g` (as of `said_at`), through `o`; none for today's behaviour.
    pub fn marks(
        &self,
        store: &crate::store::Store,
        o: &theseus_ontology::Ontology,
        g: &crate::view::select::glance::Glance,
        said_at: u64,
    ) -> Option<theseus_judge::builders::FocusMarks> {
        let t = topics_of(store, o, g, said_at);
        let a = theseus_judge::builders::FocusAnswer {
            focus: &self.focus,
            sure: self.sure,
            resumed: self.resumed.as_deref(),
        };
        theseus_judge::builders::focus_marks(&a, &t.here, &t.everywhere)
    }
}

/// How the route lane met the focus answer (issue 115), for the route row's context: ids and numbers only.
#[derive(Debug, Clone, Default)]
pub struct Met {
    /// The read, when the answer came in time.
    pub read: Option<Read>,
    /// How long the route lane waited for it, in milliseconds.
    pub waited_ms: u64,
    /// The answer did not come within [`FOCUS_WAIT`].
    pub late: bool,
}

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
            && self
                .pack(&self.placed_draft(FOCUS_PACK, &msg.session_id))
                .is_some()
            && self
                .mode_for(
                    &self.placed_draft(FOCUS_PACK, &msg.session_id),
                    &msg.session_id,
                )
                .mode
                != PackMode::Off
    }

    /// Whether the version standing in focus.v1's place feeds the route its marks: the root, which acts as the
    /// route acts (issue 115), or a learned or drafted version the ladder put in a canary or live. One placed in
    /// shadow is asked in shadow once the route has answered, and the route reads no marks of it (bundle 246,
    /// review r1).
    pub(super) fn focus_feeds_route(&self, msg: &Inbound) -> bool {
        let name = self.placed_draft(FOCUS_PACK, &msg.session_id);
        name == FOCUS_PACK || self.mode_for(&name, &msg.session_id).mode >= PackMode::Canary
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
        topics_of(&self.store, &o, g, said_at).recent
    }
}

/// The topics of a glance's exchanges (issue 107; read by the marks since issue 115): each HERE and EVERYWHERE
/// exchange's own topic ids, in the glance's order, and the recent topics the focus state lists.
pub struct GlanceTopics {
    /// The categories those exchanges were filed under, newest exchange first, each once (at its newest touch), at
    /// most [`FOCUS_TOPICS`].
    pub recent: Vec<RecentTopic>,
    /// Each HERE exchange's topic ids, oldest first, as the glance holds them.
    pub here: Vec<Vec<String>>,
    /// Each EVERYWHERE exchange's topic ids, oldest first.
    pub everywhere: Vec<Vec<String>>,
}

/// [`GlanceTopics`] of `g`, as of `said_at`, through the ontology `o` (the daemon's and the replay's one reader).
pub fn topics_of(
    store: &crate::store::Store,
    o: &theseus_ontology::Ontology,
    g: &crate::view::select::glance::Glance,
    said_at: u64,
) -> GlanceTopics {
    let of = |s: &crate::view::select::glance::Seen| {
        crate::item_labels::topics(store, o, &s.turn_id).unwrap_or_default()
    };
    let here: Vec<Vec<String>> = g.here.iter().map(of).collect();
    let everywhere: Vec<Vec<String>> = g.everywhere.iter().map(of).collect();
    let mut seen: Vec<(&crate::view::select::glance::Seen, &Vec<String>, bool)> = g
        .here
        .iter()
        .zip(&here)
        .map(|(s, t)| (s, t, true))
        .chain(
            g.everywhere
                .iter()
                .zip(&everywhere)
                .map(|(s, t)| (s, t, false)),
        )
        .collect();
    seen.sort_by_key(|(s, _, _)| std::cmp::Reverse(s.end_ms.unwrap_or(s.start_ms)));
    let mut recent: Vec<RecentTopic> = Vec::new();
    for (s, ids, at_here) in seen {
        for id in ids {
            if recent.len() >= FOCUS_TOPICS || recent.iter().any(|t| &t.id == id) {
                continue;
            }
            let name = o
                .categories()
                .find(|c| c.id.as_str() == id)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            recent.push(RecentTopic {
                id: id.clone(),
                name,
                minutes_ago: said_at.saturating_sub(s.end_ms.unwrap_or(s.start_ms)) / 60_000,
                here: at_here,
            });
        }
    }
    GlanceTopics {
        recent,
        here,
        everywhere,
    }
}

impl JudgeService {
    /// The blocking half: the state, its blob staged for the sink, and the reservation. `None`: nothing to send.
    fn prepare_focus(
        &self,
        msg: &Inbound,
        id: String,
        today: &str,
        first: bool,
    ) -> Option<(
        Arc<super::Built>,
        Ask,
        theseus_judge::price::Micros,
        super::Beside,
    )> {
        // The version standing in focus.v1's place (issue 118).
        let pack = self.pack(&self.placed_draft(FOCUS_PACK, &msg.session_id))?;
        let t0 = Instant::now();
        let (input, topics) = self.focus_input(msg);
        let (here, everywhere) = (
            input.here.as_ref().map_or(0, |h| h.lines.len()),
            input.everywhere.len(),
        );
        let scrub = ScrubWith(self.scrubber.clone());
        let input = Input::Focus(input);
        let state = theseus_judge::prepare(&pack, &input, &scrub).ok()?;
        if first {
            self.created_beside(&pack, &input, &msg.session_id, &msg.turn_id);
        }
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
        // Shadow, whatever the ladder says, unless the route reads it (issue 115): then it acts as the route acts,
        // live when the turn's route is live or in a canary, and the row names its reader.
        let _ = self.ask_mode(&pack.name(), &mut context);
        let mode = match first && msg.route >= PackMode::Canary {
            true => Mode::Live,
            false => Mode::Shadow,
        };
        if first {
            context["read_by"] =
                json!(self.placed_draft(super::inbound::ROUTE_PACK, &msg.session_id));
        }
        let mut ask = Ask::new(pack, &state, mode, context);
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
    tokio::spawn(judge_focus(me.clone(), msg.clone(), Some(rx), None));
    Some(tx)
}

/// The focus ask a route that reads the marks waits for (issue 115): started at once, from the point's own task,
/// its read coming back on the receiver (`None` when it was not answered). `None` when `msg` is not asked about.
pub(super) fn start_first(
    svc: &JudgeService,
    me: &Weak<JudgeService>,
    msg: &Inbound,
) -> Option<tokio::sync::oneshot::Receiver<Option<Read>>> {
    if !svc.focus_wanted(msg) {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(judge_focus(me.clone(), msg.clone(), None, Some(tx)));
    Some(rx)
}

/// The route lane's wait for the focus answer (issue 115): at most [`FOCUS_WAIT`], on the runtime's timer.
pub(super) async fn meet(first: Option<tokio::sync::oneshot::Receiver<Option<Read>>>) -> Met {
    let Some(rx) = first else {
        return Met::default();
    };
    let t0 = tokio::time::Instant::now();
    let got = tokio::time::timeout(FOCUS_WAIT, rx).await;
    let waited_ms = t0.elapsed().as_millis() as u64;
    match got {
        Ok(read) => Met {
            read: read.ok().flatten(),
            waited_ms,
            late: false,
        },
        Err(_) => Met {
            read: None,
            waited_ms,
            late: true,
        },
    }
}

/// The route lane has answered (or there was none): the focus task may go.
pub(super) fn open(gate: &mut Option<tokio::sync::oneshot::Sender<()>>) {
    if let Some(g) = gate.take() {
        let _ = g.send(());
    }
}

/// The focus ask of one message, in its own task. In shadow it waits for `gate` (the route lane answered, or the
/// point asked no route pack), then builds its state and asks in a request of its own; a gate dropped unopened asks
/// nothing. Read by the route (`reply`, issue 115) it has no gate: it goes at once, at the turn's urgency, and sends
/// its read back as soon as it is answered. The service is held only around the blocking half, never across the
/// call.
pub(super) async fn judge_focus(
    me: Weak<JudgeService>,
    msg: Inbound,
    gate: Option<tokio::sync::oneshot::Receiver<()>>,
    mut reply: Option<tokio::sync::oneshot::Sender<Option<Read>>>,
) {
    // In shadow, only once the route lane has answered. A gate dropped unopened (the point sent nothing: its budget
    // paused, its state not built) asks nothing either, so a shadow focus ask can never go ahead of a route verdict.
    if let Some(gate) = gate {
        if gate.await.is_err() {
            return;
        }
    }
    let t_path = Instant::now();
    let first = reply.is_some();
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let total = svc.cfg.total_secs;
    let id = theseus_judge::judge::new_id();
    let day = today.clone();
    let prepared = tokio::task::spawn_blocking(move || svc.prepare_focus(&msg, id, &day, first))
        .await
        .ok()
        .flatten();
    let Some((built, ask, need, beside)) = prepared else {
        return;
    };
    let wrote = beside.spawn(&me);
    let t0 = Instant::now();
    // Read by the route, it is asked as the route lane is (a permit waited for, not shed); else in shadow.
    let urgency = match first {
        true => Urgency::live(Duration::from_secs(total)),
        false => Urgency::Shadow,
    };
    let mut judgments = built
        .judge
        .inner()
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency,
        })
        .await;
    let call_ms = t0.elapsed().as_millis() as u64;
    if let Some(tx) = reply.take() {
        let _ = tx.send(judgments.first().and_then(Read::of));
    }
    // What the turn waited for it: the whole of it up to the bound, and whether it came past the bound.
    let path_ms = t_path.elapsed().as_millis() as u64;
    let bound = FOCUS_WAIT.as_millis() as u64;
    for j in &mut judgments {
        if first {
            j.context["on_path_ms"] = json!(path_ms.min(bound));
        }
        if let Some(f) = j.context.get_mut("focus").and_then(|f| f.as_object_mut()) {
            f.insert("call_ms".into(), json!(call_ms));
            if first {
                f.insert("late".into(), json!(path_ms > bound));
            }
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
