//! `defcon.v1` (issue 87, slice 4): the DEFCON tender asks Jev for a level over the open signals, off every turn's
//! path, at most once a minute. Built as `delay.v1` is: the state built and its blob staged off the worker, the
//! shadow budget's frame beside the call.
//!
//! The verdict is two choices and **no text** (`theseus_judge::Answer` holds no sentence). The words the owner and
//! the model read are composed by `defcon/words.rs` from the choices. A `None` means the judge did not answer, for
//! any reason (the pack or the judge off, the day's limit, a time-out, a failure): the tender then shows
//! `min(floor, 3)` while a signal is open, never a silent 4.

use std::sync::{Arc, Weak};

use serde_json::json;
pub use theseus_judge::builders::defcon::{DefconInput, DefconSignal};
use theseus_judge::{
    Answer, Ask, DecisionPoint, Input, Judge, Judgment, JudgmentSink, Mode, Outcome, Pack, Urgency,
};
use tokio::sync::oneshot;

use super::{spend, JudgeService, Prepared, ScrubWith};
use crate::config::PackMode;

/// The pack.
pub const PACK: &str = "defcon.v1";

/// The judge's session word: DEFCON is no session's.
const SESSION: &str = "defcon";

/// What the tender reads of a judgment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefconVerdict {
    /// 1 to 4: the `level` question's choice where its band reached the confirm bar, else its declared `no_match`
    /// (`watch`, 3).
    pub level: u8,
    /// The `concern` question's choice, the same way; none when it gave none.
    pub concern: Option<String>,
    /// The judgment's id.
    pub judgment: String,
}

/// A level option's number.
pub fn level_of(option: &str) -> Option<u8> {
    Some(match option {
        "normal" => 4,
        "watch" => 3,
        "guarded" => 2,
        "locked" => 1,
        _ => return None,
    })
}

impl DefconVerdict {
    /// The verdict a judgment acts with: answered, by its pinned model, in a mode that acts. A shadow judgment, a
    /// failed one and one with no `level` choice give none.
    pub fn of(j: &Judgment) -> Option<Self> {
        if j.mode == Mode::Shadow || !matches!(j.outcome, Outcome::Answered) || !j.actionable() {
            return None;
        }
        let level = j.answer("level")?;
        if !matches!(level.answer, Answer::Choice { .. }) {
            return None;
        }
        let level = level_of(level.ran()?)?;
        let concern = j
            .answer("concern")
            .filter(|a| matches!(a.answer, Answer::Choice { .. }))
            .and_then(|a| a.ran())
            .map(str::to_string);
        Some(Self {
            level,
            concern,
            judgment: j.id.clone(),
        })
    }
}

/// How long a reading waits for the judge's key to resolve: the bound a turn waits for its secrets.
const KEY_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

impl JudgeService {
    /// Ask `defcon.v1` about the open signals. `None`: the judge did not answer (see the module).
    pub async fn judge_defcon(&self, input: DefconInput) -> Option<DefconVerdict> {
        // The version standing in defcon.v1's place (issue 118).
        let name = self.placed_draft(PACK, SESSION);
        if self.mode_for(&name, SESSION).mode == PackMode::Off {
            return None;
        }
        // The key is resolved after the daemon serves, and the first reading after a start can come before it
        // (issue 93: at a start with no saved level, 183 ms before it, so the call was skipped for want of a key and
        // the display read "the judge did not answer"). Wait for it, as a turn waits for its secrets.
        let _ = self.secrets.wait(&self.cfg.key_secret, KEY_WAIT).await;
        let pack = self.pack(&name)?;
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let (tx, rx) = oneshot::channel();
        rt.spawn(judge_one(self.me.clone(), pack, input, tx));
        rx.await.ok().flatten()
    }

    fn prepare_defcon(
        &self,
        pack: Arc<Pack>,
        input: DefconInput,
        today: &str,
    ) -> Option<(Prepared, super::Beside)> {
        let scrub = ScrubWith(self.scrubber.clone());
        let input = Input::Defcon(input);
        let state = theseus_judge::prepare(&pack, &input, &scrub).ok()?;
        self.created_beside(&pack, &input, SESSION, &theseus_judge::judge::new_id());
        let blob = self.stage_blob(state.state.json.as_bytes());
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let mut context = json!({
            "session": SESSION, "purpose": "defcon", "baseline": "rules", "blob": blob,
        });
        let mode = self.ask_mode(&pack.name(), &mut context);
        let ask = Ask::new(pack, &state, mode, context);
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        let beside = self.reserve_beside(today, need, spend::Class::of(ask.mode))?;
        Some((Prepared { built, ask, need }, beside))
    }
}

async fn judge_one(
    me: Weak<JudgeService>,
    pack: Arc<Pack>,
    input: DefconInput,
    tx: oneshot::Sender<Option<DefconVerdict>>,
) {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else {
        let _ = tx.send(None);
        return;
    };
    let total = std::time::Duration::from_secs(svc.cfg.total_secs);
    let day = today.clone();
    let prepared = tokio::task::spawn_blocking(move || svc.prepare_defcon(pack, input, &day))
        .await
        .ok()
        .flatten();
    let Some((Prepared { built, ask, need }, beside)) = prepared else {
        let _ = tx.send(None);
        return;
    };
    let wrote = beside.spawn(&me);
    let judgments = built
        .judge
        .inner()
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency: Urgency::live(total),
        })
        .await;
    let verdict = judgments.iter().find_map(DefconVerdict::of);
    let _ = tx.send(verdict);
    for j in &judgments {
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
