//! `undo.v1` on the tool gate's own path (theseus-p5kln, row B6
//! `theseus-2yowd`): is this call reversible, and if it is not, what shape
//! should the same work take instead?
//!
//! The pack is `crates/theseus-judge/packs/undo.v1.toml` and its header is
//! the design of the question. `docs/design/undo-v1.md` is the design of the
//! consumption. This module is the dispatch between them: it builds the
//! state, asks once, and hands the gate a [`UndoVerdict`] it can act on.
//!
//! **BLOCKING, UNLIKE EVERY OTHER PACK AT THE GATE.** The gate's security pack
//! (`security.v6` since issue 105) is asked after the gate has decided and the
//! gate never waits for it
//! (`judge/gate.rs`). This one decides, so the call waits — at most [`WAIT`],
//! which is the pack's own `on_path_p95` rollback bar (300 ms) and not a
//! number chosen here. A verdict that misses the wait acts on nothing; its
//! row still lands, so the learning ledger keeps it.
//!
//! **FAIL OPEN, DELIBERATELY**, as the pack's header says in those words.
//! Every one of these leaves the call to the ordinary order: the judge off,
//! the pack off, the credential unresolved, the breaker open, the call
//! shed, the wait missed, and an answer **under the question's confirm bar**.
//! [`UndoVerdict::of`] is where the last of those is read, and it is the
//! pack's own rule quoted: "when the answer is under the question's confirm
//! bar, the call proceeds under the ordinary order".
//!
//! **THE ONE-WAY FLOOR, SINCE `p5kln-location-facts` PIECE 4** (the owner,
//! 2026-11-13 12:22, S25-1, whose whole message was *"Yes"*). For a plain file
//! write or edit whose resolved word says nothing holds a copy, the call is
//! held whatever the model answers. The decision is `undo/floor.rs`, it is
//! read in [`UndoVerdict::with_floor`], and it is ONE DIRECTION: it can turn a
//! `reversible` answer into an ordinary hold and it can never lower one. It
//! does not change the fail-open rule below — it acts only where the model
//! ANSWERED the deciding question, so a judge that is off, failed
//! or late still leaves the call to the ordinary order.
//!
//! **WHAT IS NOT RESOLVED FOR v1, and why each is the safe direction.**
//! `remote_keeps` stays `unknown` (`p5kln-remote-keeps`: it is an API call,
//! and the gate's path has none), which the pack reads as keeping nothing, so
//! a remote write reads as a loss and is held rather than run. `posture` is
//! empty because 0d runs **before** the order: there is no posture yet, and
//! the field's own comment calls it context only.
//!
//! **`read_this_session` IS RESOLVED SINCE `p5kln-location-facts`**, and the
//! sentence that used to stand here said it never could be: that it needed a
//! page of the session's nodes that a 300 ms path would not buy. The scan was
//! never needed. `toolrun::reads` already keeps a per-session, in-memory,
//! capped board of the files this session was handed, for the stale-edit
//! guard, keyed by size and mtime so a change by anyone else is detected; the
//! row added the two words that board was missing — a write leaves a note,
//! and a window read is marked as not whole — and asks it once per target.
//! The cost is one `stat` a target, not a page of nodes. After a restart the
//! board is empty, so the answer is false for everything, which is the same
//! safe direction the old hard `false` always took — now taken only when it
//! is true.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use serde_json::{json, Value};
use theseus_judge::band::{Band, Top};
use theseus_judge::builders::UndoInput;
use theseus_judge::{
    Answer, Ask, DecisionPoint, Input, Judge, Judgment, JudgmentSink as _, Outcome, Pack, Urgency,
};
use tokio::sync::oneshot;

use super::{spend, JudgeService, Prepared, ScrubWith};
use crate::config::PackMode;

/// The pack this layer asks, as the config's switch names it.
pub use crate::config::UNDO_PACK as PACK_NAME;
/// Short, for this module's own reads.
const PACK: &str = PACK_NAME;

#[path = "undo/state.rs"]
pub(crate) mod state;

#[path = "undo/floor.rs"]
pub(crate) mod floor;

/// The question whose answer decides, the one that words the hold, and (since `undo.v3`, issue 97) the one that
/// words the card: where what a raised call cannot take back would go. `sends` decides nothing.
pub const VERDICT: &str = "reversible";
pub const SHAPE: &str = "shape";
pub const SENDS: &str = "sends";

/// The three options of the deciding question, as the pack names them.
pub const REVERSIBLE: &str = "reversible";
pub const RESHAPEABLE: &str = "irreversible_reshapeable";
pub const FINAL: &str = "irreversible_final";

/// The most `reversible` may still weigh in an answer under the bar that holds its call all the same (issue 179): the
/// answer is split between the two irreversible ones, so it is unsure which kind of loss this is, not whether there is
/// one. It is read as the lesser of the two, a hold, which costs one more try. Set on `undo.v3`'s 130 cases, before
/// the 16 fresh ones were asked.
const LOSS_SURE: f64 = 0.30;

/// The most the gate waits for the verdict: the pack's own `on_path_p95`
/// rollback bar. A verdict later than this acts on nothing.
pub const WAIT: Duration = Duration::from_millis(300);

/// The most pieces of one long command that are waited for side by side, each for its own [`WAIT`].
const AT_ONCE: usize = 6;

/// What a rig of the tests gave the wait instead of [`WAIT`], in milliseconds (0: nothing, the wait is [`WAIT`]).
#[cfg(test)]
static WAIT_FOR_TESTS_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A rig about what the gate does with a verdict, not about how fast one comes, gives the verdict time to come: a
/// stand-in Jev starved of a core on a crowded machine answers after [`WAIT`], and the call then goes ahead
/// unjudged, which is the rule and not what such a rig is about (theseus-20). Each test is a process of its own
/// under nextest, so the setting reaches no other test.
#[cfg(test)]
pub(crate) fn give_the_verdict_time() {
    WAIT_FOR_TESTS_MS.store(60_000, std::sync::atomic::Ordering::SeqCst);
}

/// The wait the gate applies: [`WAIT`], or what a test rig set.
fn wait() -> Duration {
    #[cfg(test)]
    {
        let ms = WAIT_FOR_TESTS_MS.load(std::sync::atomic::Ordering::SeqCst);
        if ms > 0 {
            return Duration::from_millis(ms);
        }
    }
    WAIT
}

/// What the pack said about one call, once the fail-open rule has been
/// applied: [`Says::Reversible`] is also what a non-answer comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Says {
    /// Nothing is lost, or what is lost can be put back: the call goes into
    /// the ordinary order and the gate is the gate it was in 1.0.4.
    Reversible,
    /// Something would be lost and the same work has a shape that keeps a
    /// way back: the call is held and the model re-plans it.
    Reshapeable,
    /// Something would be lost and no shape of the same call keeps a way
    /// back: the gate's posture is raised to `approve`.
    Final,
}

/// One call's verdict as the gate reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct UndoVerdict {
    pub judgment: String,
    pub says: Says,
    /// The shape the pack chose for a call that loses something, at or above
    /// the `shape` question's own confirm bar; `none` and a weaker answer
    /// are both `None`. The words are the pack's, not this module's.
    pub shape: Option<String>,
    /// Where what the call cannot take back would go (`undo.v3`'s `sends`, at or above its confirm bar; `nothing`,
    /// a weaker answer and a pack without the question are all `None`). The card's words only: it decides nothing.
    pub sends: Option<String>,
    /// The deciding answer's confidence.
    pub p: f64,
    /// Whether CODE forced this hold rather than the model choosing it
    /// (`judge/undo/floor.rs`, the owner's S25-1). It changes nothing about
    /// the hold — same status, same reshape hint, same repeat cap, same
    /// override route, which is the card's own condition — and is carried so
    /// the judgment's row can say the model's answer was not what decided.
    pub floored: bool,
}

impl UndoVerdict {
    /// The verdict a judgment says. `None`: nothing to act on — the judgment
    /// may not be acted on, the deciding question was
    /// not answered, or its answer is under the question's confirm bar (the
    /// pack's fail-open rule) and not split between the two losses alone ([`LOSS_SURE`]). A `reversible` answer gives `Some`, because
    /// the row the gate keeps should say the pack was asked and said so.
    pub fn of(pack: &Pack, j: &Judgment) -> Option<Self> {
        if !j.actionable() {
            return None;
        }
        let a = j.answer(VERDICT)?;
        let Answer::Choice {
            choice,
            probabilities,
            ..
        } = &a.answer
        else {
            return None;
        };
        if a.band.top != Top::Choice(choice.clone()) {
            return None;
        }
        let says = match choice.as_str() {
            // The pack's own fail-open rule: under the question's confirm bar
            // the call proceeds under the ordinary order, unless what is unsure
            // is only which loss it is ([`LOSS_SURE`]).
            _ if a.band.band == Band::Escalate => {
                let reversible = probabilities.iter().find(|(o, _)| o == REVERSIBLE)?.1;
                if reversible > LOSS_SURE {
                    return None;
                }
                Says::Reshapeable
            }
            RESHAPEABLE => Says::Reshapeable,
            FINAL => Says::Final,
            // `no_match` is `reversible`, for the same reason.
            _ => Says::Reversible,
        };
        Some(Self {
            judgment: j.id.clone(),
            says,
            shape: shape_of(pack, j),
            sends: sends_of(pack, j),
            p: a.band.value,
            floored: false,
        })
    }

    /// The verdict with **the one-way floor** applied (`undo/floor.rs`; the
    /// owner, 2026-11-13 12:22, S25-1: a plain file write whose resolved word
    /// says nothing holds a copy is held *whatever the model answers*).
    /// `floor` is what [`floor::forces_hold`] said about the same resolved
    /// words the request carried.
    ///
    /// **ONE DIRECTION.** It can turn a `reversible` answer, or an answer the
    /// fail-open rule would have run, into an ordinary hold. It never lowers
    /// one: a model that said `irreversible_reshapeable` already holds, and
    /// one that said `irreversible_final` holds MORE — that answer reaches the
    /// owner, where a hold costs one model loop and does not — so both stand
    /// untouched.
    ///
    /// **IT ACTS ONLY WHERE THE MODEL ANSWERED**, which is the whole of what
    /// "whatever the model answers" asks for. Every arm where the pack was not
    /// acted on at all — the judge off, the pack off, the judgment
    /// failed or skipped, the 300 ms wait missed — still fails open, because
    /// failing closed there would make Jev a hard dependency of writing a
    /// file, which is the property this layer's header puts out of reach. An
    /// answer UNDER the question's confirm bar is not one of those arms: the
    /// model answered, so the floor acts, and that is the case the eval set
    /// calls `f4`.
    pub fn with_floor(pack: &Pack, j: &Judgment, floor: bool) -> Option<Self> {
        let model = Self::of(pack, j);
        if !floor {
            return model;
        }
        match model {
            Some(v) if v.holds() || v.raises() => Some(v),
            Some(v) => Some(Self {
                says: Says::Reshapeable,
                floored: true,
                ..v
            }),
            None => answered(j).map(|(judgment, p)| Self {
                judgment,
                says: Says::Reshapeable,
                shape: shape_of(pack, j),
                sends: sends_of(pack, j),
                p,
                floored: true,
            }),
        }
    }

    /// The stricter of two pieces' verdicts on one call ([`state::UndoCall::pieces`]): final, then to be reshaped,
    /// then reversible; the earlier piece's where they are alike.
    pub fn stricter(self, other: Self) -> Self {
        let rank = |v: &Self| match v.says {
            Says::Reversible => 0,
            Says::Reshapeable => 1,
            Says::Final => 2,
        };
        match rank(&other) > rank(&self) {
            true => other,
            false => self,
        }
    }

    /// Whether the call is held here, before `order` runs (consumption point
    /// one, `docs/design/undo-v1.md`).
    pub fn holds(&self) -> bool {
        self.says == Says::Reshapeable
    }

    /// Whether the decision `order` returned is raised to `approve`
    /// (consumption point two).
    pub fn raises(&self) -> bool {
        self.says == Says::Final
    }

    /// The pack's own sentence for where the call's effect goes, for the card's words (issue 97).
    /// None when `sends` named no place, or when the pack has no such question.
    pub fn sends_means(&self, pack: &Pack) -> Option<String> {
        let id = self.sends.as_deref()?;
        let q = pack.question(SENDS)?;
        q.options
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| o.means.clone())
    }

    /// The pack's own sentence for the shape it chose, for the hold's words.
    /// None when it chose none, or when the pack has no such option.
    pub fn shape_means(&self, pack: &Pack) -> Option<String> {
        let id = self.shape.as_deref()?;
        let q = pack.question(SHAPE)?;
        q.options
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| o.means.clone())
    }
}

/// The judgment's id and the deciding answer's confidence where the model
/// ANSWERED the deciding question, whatever it answered and at whatever
/// confidence. `None` is every arm where the pack was not acted on at all.
///
/// It is deliberately looser than [`UndoVerdict::of`] in one place: `of`
/// requires the band's top to be the chosen option, because it is reading WHAT
/// the model decided. The floor does not read what the model decided, only
/// that it decided, so that guard would be an answer-dependent floor — which
/// is the one thing a floor must not be.
fn answered(j: &Judgment) -> Option<(String, f64)> {
    if !j.actionable() {
        return None;
    }
    let a = j.answer(VERDICT)?;
    let Answer::Choice { .. } = &a.answer else {
        return None;
    };
    Some((j.id.clone(), a.band.value))
}

/// Where the pack said the call's effect goes, at or above the `sends` question's confirm bar; `nothing` is no place,
/// and so is a pack that does not ask it (`undo.v2`).
fn sends_of(pack: &Pack, j: &Judgment) -> Option<String> {
    let a = j.answer(SENDS)?;
    let Answer::Choice { choice, .. } = &a.answer else {
        return None;
    };
    if a.band.band == Band::Escalate
        || a.band.top != Top::Choice(choice.clone())
        || choice == "nothing"
    {
        return None;
    }
    pack.question(SENDS)?
        .options
        .iter()
        .any(|o| &o.id == choice)
        .then(|| choice.clone())
}

/// The shape the pack chose, at or above the `shape` question's confirm bar;
/// `none` is no shape.
fn shape_of(pack: &Pack, j: &Judgment) -> Option<String> {
    let a = j.answer(SHAPE)?;
    let Answer::Choice { choice, .. } = &a.answer else {
        return None;
    };
    if a.band.band == Band::Escalate || choice == "none" {
        return None;
    }
    pack.question(SHAPE)?
        .options
        .iter()
        .any(|o| &o.id == choice)
        .then(|| choice.clone())
}

impl JudgeService {
    /// Whether the gate asks this pack at all: false with the judge off or
    /// the pack switched off, so the gate's path reads nothing more and
    /// never builds a state (`[judge] reversibility = false` is one way).
    pub fn undo_on(&self, session: &str) -> bool {
        self.mode_for(&self.placed(PACK, session), session).on()
    }

    /// Ask the pack about one planned call, and wait at most [`WAIT`] for the
    /// answer. A program call too long for one state is asked in pieces, a few at
    /// a time, and the strictest answer holds (issue 174); a piece with no answer
    /// in its time holds nothing by itself. `None`: nothing was asked, Jev gave
    /// no answer in time, or every answer fails open. The asks are left to
    /// finish and be recorded either way.
    pub async fn judge_undo(&self, call: state::UndoCall) -> Option<UndoVerdict> {
        let session = call.session_id.clone();
        if !self.undo_on(&session) {
            return None;
        }
        let pack = self.pack(&self.placed(PACK, &session))?;
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let pieces = call.pieces(&ScrubWith(self.scrubber.clone()));
        let asked = pieces.into_iter().map(|piece| {
            let (rt, me, pack) = (rt.clone(), self.me.clone(), pack.clone());
            async move {
                let (tx, rx) = oneshot::channel();
                rt.spawn(judge_one(me, pack, piece, tx));
                tokio::time::timeout(wait(), rx).await
            }
        });
        let said: Vec<_> = futures_util::stream::iter(asked)
            .buffered(AT_ONCE)
            .collect()
            .await;
        (said.into_iter())
            .filter_map(|v| v.ok()?.ok())
            .reduce(UndoVerdict::stricter)
    }

    /// The blocking half: the tree probed for each target's recovery word,
    /// the state built under the pack's cap, its blob staged for the sink,
    /// and the reservation, its frame left beside the call. `None`: nothing
    /// to send.
    ///
    /// The third of the tuple is **the one-way floor's answer** about this
    /// call (`undo/floor.rs`), read from the SAME resolved words the request
    /// carries, so what the floor saw and what the model was shown cannot
    /// differ. It is carried through to the verdict rather than acted on here,
    /// because the floor is one direction only and the model may still hold
    /// more than it does.
    fn prepare_undo(
        &self,
        pack: Arc<Pack>,
        call: &state::UndoCall,
        today: &str,
    ) -> Option<(Prepared, super::Beside, bool)> {
        let mut probe = state::NoGitUnder {
            inner: theseus_judge::builders::GitCli::default(),
            root: call.no_git_under.clone(),
        };
        let input: UndoInput = state::input_of(call, &mut probe);
        let floor = floor::forces_hold(call, &input);
        let scrub = ScrubWith(self.scrubber.clone());
        let input = Input::Undo(input);
        let state = theseus_judge::prepare(&pack, &input, &scrub).ok()?;
        let blob = self.stage_blob(state.state.json.as_bytes());
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let context = json!({
            "session": call.session_id, "turn": call.turn_id, "tool": call.tool,
            "baseline": "posture", "blob": blob, "point": "gate",
            "wait_ms": WAIT.as_millis() as u64,
        });
        let mode = self.ask_mode(&pack.name(), &context);
        let ask = Ask::new(pack, &state, mode, context);
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask));
        let beside = self.reserve_beside(today, need)?;
        Some((Prepared { built, ask, need }, beside, floor))
    }
}

/// One call's judgment, in its own task. The service is held only around the
/// blocking halves, never across the call. The waiting gate gets the verdict
/// before the row is recorded; the row says whether it took it.
async fn judge_one(
    me: Weak<JudgeService>,
    pack: Arc<Pack>,
    call: state::UndoCall,
    tx: oneshot::Sender<UndoVerdict>,
) {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let total = Duration::from_secs(svc.cfg.total_secs);
    let day = today.clone();
    let prepared = tokio::task::spawn_blocking(move || svc.prepare_undo(pack, &call, &day))
        .await
        .ok()
        .flatten();
    let Some((Prepared { built, ask, need }, beside, floor)) = prepared else {
        return;
    };
    let wrote = beside.spawn(&me);
    let pack = ask.pack.clone();
    let t0 = Instant::now();
    // The call runs to its own deadline past the gate's wait, so a late
    // verdict is still recorded for the learning ledger.
    let mut judgments = built
        .judge
        .inner()
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency: Urgency::live(total),
        })
        .await;
    let ms = t0.elapsed().as_millis() as u64;
    let mut tx = Some(tx);
    for j in &mut judgments {
        let verdict = UndoVerdict::with_floor(&pack, j, floor);
        let says = verdict.as_ref().map(|v| says_str(v.says));
        // What the MODEL said, beside what was acted on: a floored hold is
        // the one row where those differ, and the learning ledger needs both
        // or the pack would read as having said what code said for it.
        let floored = verdict.as_ref().is_some_and(|v| v.floored);
        let taken = match (verdict, tx.take()) {
            (Some(v), Some(tx)) => tx.send(v).is_ok(),
            _ => false,
        };
        if let Some(o) = j.context.as_object_mut() {
            o.insert(
                "undo".into(),
                json!({"says": says, "taken": taken, "ms": ms, "floored": floored}),
            );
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

/// The verdict's word, for a row and for a judgment's context.
pub fn says_str(s: Says) -> &'static str {
    match s {
        Says::Reversible => REVERSIBLE,
        Says::Reshapeable => RESHAPEABLE,
        Says::Final => FINAL,
    }
}

/// Whether the pack reads as off for the whole daemon, for health's line.
pub fn off(mode: PackMode) -> bool {
    mode == PackMode::Off
}

/// A `Value` that is not an object or is empty reads as no other arguments.
pub(crate) fn other_args(v: &Value) -> Option<Value> {
    match v {
        Value::Object(m) if m.is_empty() => None,
        Value::Null => None,
        other => Some(other.clone()),
    }
}

#[cfg(test)]
#[path = "undo/tests.rs"]
mod tests;
