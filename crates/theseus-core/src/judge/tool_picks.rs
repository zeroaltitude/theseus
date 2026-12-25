//! `tools.v1` (issue 137): Jev reads the message in focus and every tool the turn's place may use, one Choice
//! whose options are the tools, and its probabilities say which the message needs. The turn loads the confident
//! picks before its first request (`tools_defer::picks`, `turn/picks_step.rs`).
//!
//! - **One request a prompt**, started at the inbound point beside the route pack, in a task of its own: the
//!   state, its blob, the reservation, the call and the record are the task's, as `families.v1`'s are. Its cost is
//!   in the `judge.call` row the sink writes (context `purpose: "tools"`).
//! - **The answer is the probabilities**, in a judgment that acts (canary or live), whatever its band: the pick rule
//!   reads them, not the choice. A timeout, a failure, the day's budget spent, or Jev known unreachable gives none,
//!   and the turn goes on with the menu alone.

use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::json;
use theseus_judge::builders::{ToolOption, ToolsInput};
use theseus_judge::{
    Answer, Ask, DecisionPoint, Input, Judge, Judgment, JudgmentSink, Outcome, Pack, Urgency,
};
use tokio::sync::oneshot;

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;
use crate::secrets::SecretState;
use crate::trace::Trace;

/// The pack (issue 137).
pub const PACK: &str = "tools.v1";
/// Its one question.
pub const QUESTION: &str = "pick";

/// Jev's probability for each option (a tool's wire name, or `none`), as it answered them.
pub type Probs = Vec<(String, f64)>;

/// What the turn asks about.
pub struct Picks {
    pub session_id: String,
    pub turn_id: String,
    pub message: String,
    pub tools: Vec<ToolOption>,
}

/// The probabilities a judgment gives, in one that acts; none from a failure or another answer.
pub fn probs(j: &Judgment) -> Probs {
    if !j.actionable() {
        return Vec::new();
    }
    j.answer(QUESTION)
        .and_then(|a| match &a.answer {
            Answer::Choice { probabilities, .. } => Some(probabilities.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

impl JudgeService {
    /// Start `tools.v1` about `p`'s tools and hand back where its probabilities land; none when there is nothing
    /// to ask, the pack is off, or Jev is known unreachable. The turn's trace gets the judgment's mark.
    pub fn tools_start(&self, trace: &mut Trace, p: Picks) -> Option<oneshot::Receiver<Probs>> {
        let name = self.placed(PACK, &p.session_id);
        if p.tools.is_empty() || self.mode_for(&name, &p.session_id).mode == PackMode::Off {
            return None;
        }
        if self.jev_unreachable() {
            return None;
        }
        let pack = self.pack(&name)?;
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let id = theseus_judge::judge::new_id();
        trace.mark(
            "judge",
            "mark",
            json!({"pack": name, "point": "inbound", "mode": "live", "judgment": id}),
        );
        let (tx, rx) = oneshot::channel();
        rt.spawn(judge_tools(self.me.clone(), pack, p, id, tx));
        Some(rx)
    }
}

/// The warm-up's session and turn (issue 144): none of a person's, so its judgment names no conversation.
pub const WARM_SESSION: &str = "";

/// How long the warm-up waits for Jev's key after serving. The vault's keys resolve after the socket serves (293 ms
/// later on the machine this was found on), and a first round that failed is tried again within it.
pub const WARM_KEY_WAIT: Duration = Duration::from_secs(60);

impl JudgeService {
    /// One `tools.v1` call once the daemon serves and Jev's key has resolved, off every turn's path (issue 144): the
    /// first turn after a restart found its pick 318 ms late (after the route's wait), while later ones took about
    /// 105 ms. The pack's first preparation and Jev's first answer for it are paid here instead. Its cost is one
    /// small judgment's, in the `judge.call` row as any; nothing with the judge or the pack off, Jev known
    /// unreachable, or no key within `key_wait`. The handle says whether Jev answered.
    pub fn warm_picks(&self, key_wait: Duration) -> Option<tokio::task::JoinHandle<bool>> {
        if !self.cfg.enabled {
            return None;
        }
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let key = self.key_ready();
        let me = self.me.clone();
        Some(rt.spawn(async move {
            let t0 = std::time::Instant::now();
            let ready = tokio::time::timeout(key_wait, key).await.unwrap_or(false);
            let key_ms = t0.elapsed().as_millis() as u64;
            if !ready {
                tracing::info!(
                    key_ms,
                    "judge: tools.v1 not warmed: Jev's key did not resolve (issue 144)"
                );
                return false;
            }
            // Before the ladder is read every pack is off: the warm-up reads it itself, on no turn's path.
            let svc = me.upgrade();
            let small = tokio::task::spawn_blocking(move || {
                let svc = svc?;
                svc.read_ladder();
                svc.warm_ask()
            });
            let Some((pack, p)) = small.await.ok().flatten() else {
                return false;
            };
            let t0 = std::time::Instant::now();
            let (tx, rx) = oneshot::channel();
            judge_tools(me, pack, p, theseus_judge::judge::new_id(), tx).await;
            let answered = rx.await.is_ok_and(|p| !p.is_empty());
            tracing::info!(
                ms = t0.elapsed().as_millis() as u64,
                key_ms,
                answered,
                "judge: tools.v1 warmed once after serving (issue 144)"
            );
            answered
        }))
    }

    /// Resolves when Jev's key is ready, through a failed round and its retry; false when the config names no such
    /// secret or the board is gone. It holds the board's receiver alone, so a waiting warm-up keeps nothing alive.
    fn key_ready(&self) -> impl std::future::Future<Output = bool> + Send + 'static {
        let mut states = self.secrets.subscribe();
        let name = self.cfg.key_secret.clone();
        async move {
            let settled = states
                .wait_for(|m| matches!(m.get(&name), None | Some(SecretState::Ready(_))))
                .await;
            settled.is_ok_and(|m| m.contains_key(&name))
        }
    }

    /// The warm-up's pack and its small question, read once the key is there; none with the pack off or Jev known
    /// unreachable.
    fn warm_ask(&self) -> Option<(Arc<Pack>, Picks)> {
        let name = self.placed(PACK, WARM_SESSION);
        if self.jev_unreachable() || self.mode_for(&name, WARM_SESSION).mode == PackMode::Off {
            return None;
        }
        let tool = |name: &str, does: &str| ToolOption {
            name: name.into(),
            does: does.into(),
        };
        let p = Picks {
            session_id: WARM_SESSION.into(),
            turn_id: String::new(),
            message: "Read the file notes.txt and tell me what it says.".into(),
            tools: vec![
                tool("fs_read", "read a file"),
                tool("web_search", "search the web"),
            ],
        };
        Some((self.pack(&name)?, p))
    }
}

impl JudgeService {
    /// The blocking half: the state, its blob, the ask and the reservation.
    fn prepare_tools(
        &self,
        pack: Arc<Pack>,
        p: &Picks,
        id: String,
        today: &str,
    ) -> Option<(super::Prepared, super::Beside)> {
        let input = Input::Tools(ToolsInput {
            message: p.message.clone(),
            tools: p.tools.clone(),
        });
        let scrub = ScrubWith(self.scrubber.clone());
        let state = theseus_judge::prepare(&pack, &input, &scrub).ok()?;
        let blob = self.stage_blob(state.state.json.as_bytes());
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let mut context = json!({
            "session": p.session_id, "turn": p.turn_id,
            "purpose": "tools", "baseline": "none", "blob": blob, "on_path_ms": 0,
        });
        let mode = self.ask_mode(&pack.name(), &mut context);
        let mut ask = Ask::new(pack, &state, mode, context);
        ask.id = Some(id);
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        let beside = self.reserve_beside(today, need)?;
        Some((super::Prepared { built, ask, need }, beside))
    }
}

/// One request, in its own task: the probabilities go to the waiting turn before the record is written.
async fn judge_tools(
    me: Weak<JudgeService>,
    pack: Arc<Pack>,
    p: Picks,
    id: String,
    tx: oneshot::Sender<Probs>,
) {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let day = today.clone();
    let Ok(Some((super::Prepared { built, ask, need }, beside))) =
        tokio::task::spawn_blocking(move || svc.prepare_tools(pack, &p, id, &day)).await
    else {
        return;
    };
    let wrote = beside.spawn(&me);
    // Five seconds bounds this detached call and its record, not the turn: the turn stops waiting where the
    // route's own wait ends ([routing] max_wait_ms after the first compile), as families.v1's turn did.
    let urgency = Urgency::live(Duration::from_secs(5));
    let mut judgments = built
        .judge
        .inner()
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency,
        })
        .await;
    let mut tx = Some(tx);
    for j in &mut judgments {
        let got = probs(j);
        if let Some(o) = j.context.as_object_mut() {
            let mut top = got.clone();
            top.sort_by(|a, b| b.1.total_cmp(&a.1));
            top.truncate(5);
            o.insert("tools".into(), json!({"top": top}));
        }
        if let Some(tx) = tx.take() {
            let _ = tx.send(got);
        }
        built.judge.sink().record(j);
    }
    if let Some(w) = wrote {
        let _ = w.await;
    }
    let Some(svc) = me.upgrade() else { return };
    for j in &judgments {
        let called = !matches!(j.outcome, Outcome::Skipped { .. });
        let failed = matches!(j.outcome, Outcome::Failed { .. });
        let unknown = matches!(
            j.outcome,
            Outcome::Failed {
                usage_unknown: true,
                ..
            }
        );
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        svc.budget.settle(&today, need, spent, called, failed);
    }
}
