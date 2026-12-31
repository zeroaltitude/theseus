//! One question asked while its asker waits: the state and its blob, the day's budget reserved and settled, the call,
//! and the judgment when it may be acted on. `stuck.v1` (issue 174), `same_fault.v2` (issue 160), `same_report.v1` (issue 180)
//! and `private.v1` (`private.rs`) are asked this way; when each is asked, and what its answer does, is its asker's.

use std::sync::Arc;
use std::time::Duration;

use theseus_judge::builders::{Input, Prepared};
use theseus_judge::{Ask, DecisionPoint, Judge, Judgment, Outcome, Pack, Skip, Urgency};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// Why nobody said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silent {
    /// The judge or this question is turned off.
    Off,
    /// Theseus has just started: what is asked is not read yet.
    Starting,
    /// The day's budget is spent.
    Spent,
    /// No key.
    NoKey,
    /// Not reached: the network, an error of Jev's own, or calls held back after such ones.
    Unreached,
    /// No answer in time.
    Late,
    /// An answer that cannot be read, or one of another version of Jev.
    Unreadable,
    /// The text could not be shown whole.
    Cut,
}

impl Silent {
    /// Whether the same question may be answered a moment later.
    pub fn passes(self) -> bool {
        matches!(self, Self::Unreached | Self::Late | Self::Unreadable)
    }

    /// Why, for a person.
    pub fn words(self) -> &'static str {
        match self {
            Self::Off => {
                "Jev, or his question about what may be public, is turned off in the settings"
            }
            Self::Starting => "Theseus has only just started, and Jev cannot be asked yet",
            Self::Spent => "what Jev may cost today is spent",
            Self::NoKey => "Jev's key is not there",
            Self::Unreached => "Jev could not be reached",
            Self::Late => "Jev did not answer in time",
            Self::Unreadable => "Jev's answer could not be read",
            Self::Cut => "a part of it could not be shown to Jev whole",
        }
    }

    fn of(j: &Judgment) -> Self {
        match &j.outcome {
            Outcome::Skipped { reason } if *reason == Skip::NoKey => Self::NoKey,
            Outcome::Skipped { .. } => Self::Unreached,
            Outcome::Failed { class, .. } if class.contains("timeout") => Self::Late,
            Outcome::Failed { class, .. } if class == "malformed" => Self::Unreadable,
            Outcome::Failed { .. } => Self::Unreached,
            Outcome::Answered => Self::Unreadable,
        }
    }
}

impl JudgeService {
    /// The judgment of `root` (or of the version standing in its place, issue 118) on `input`, asked for `node` of
    /// `session`. `None` when nobody said: the pack off or not acting, Jev down or late, the day's budget spent.
    pub(super) async fn ask_one(
        &self,
        root: &str,
        of: (&str, &str),
        input: Input,
        within: Duration,
    ) -> Option<Judgment> {
        if self.jev_unreachable() {
            return None;
        }
        let pack = self.pack_asked(root, of.0).ok()?;
        let state = self.state_of(&pack, &input)?;
        self.ask_state(pack, &state, of, within).await.ok()
    }

    /// The pack that is asked for `root` in `session`, or why none is.
    pub(super) fn pack_asked(&self, root: &str, session: &str) -> Result<Arc<Pack>, Silent> {
        let name = self.placed(root, session);
        if self.mode_for(&name, session).mode == PackMode::Off {
            return Err(match self.cfg.enabled && !self.ladder_read() {
                true => Silent::Starting,
                false => Silent::Off,
            });
        }
        self.pack(&name).ok_or(Silent::Off)
    }

    /// The state `pack` is asked about for `input`, scrubbed.
    pub(super) fn state_of(&self, pack: &Pack, input: &Input) -> Option<Prepared> {
        theseus_judge::prepare(pack, input, &ScrubWith(self.scrubber.clone())).ok()
    }

    /// The judgment of `pack` on `state`, asked for `node` of `session`; or why there is none that may be acted on.
    pub(super) async fn ask_state(
        &self,
        pack: Arc<Pack>,
        state: &Prepared,
        (session, node): (&str, &str),
        within: Duration,
    ) -> Result<Judgment, Silent> {
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = self.built().map_err(|_| Silent::Unreached)?;
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(|e| {
                tracing::warn!(error = %e, pack = %pack.name(), "judge: a state's blob was not written");
                Silent::Unreached
            })?;
        let context = serde_json::json!({
            "session": session, "turn": node, "purpose": "live", "baseline": "none",
            "decision": "none", "blob": blob,
        });
        let mode = self.ask_mode(&pack.name(), &context);
        let mut ask = Ask::new(pack, state, mode, context);
        ask.id = Some(theseus_judge::new_id());
        let asks = vec![ask];
        let need = built.judge.inner().reserve_micros(&asks);
        if !self.reserve(&today, need) {
            return Err(Silent::Spent);
        }
        let j = built
            .judge
            .judge(DecisionPoint {
                asks,
                urgency: Urgency::Live {
                    deadline_ms: within.as_millis() as u64,
                },
            })
            .await
            .into_iter()
            .next()
            .ok_or(Silent::Unreached)?;
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        self.budget.settle(&today, need, spent, called, failed);
        match j.actionable() {
            true => Ok(j),
            false => Err(Silent::of(&j)),
        }
    }
}
