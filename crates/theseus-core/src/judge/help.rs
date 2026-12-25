//! `todo.v1` and `help.v1` (issue 167): whether his message names something of his own to do, asked beside the rest of the
//! inbound point, and, once the turn has ended, what may be done about each thing it named. What is made of the answers is
//! `project/heard.rs`'s; this is the names, the call and the reading of it.
//!
//! No judge, no answer, no act band: nothing is written down. There is no other way to a yes.

use theseus_judge::builders::{HelpInput, Input};
use theseus_judge::{Answer, Ask, DecisionPoint, Judge, Judgment, Outcome, Urgency};
use theseus_protocol::help::{HelpHow, Slot};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// Whether the message names a thing of his own: asked at `inbound`, in the batch.
pub const TODO_PACK: &str = "todo.v1";
/// Its one question.
pub const TODO: &str = "todo";
/// What may be done about one thing.
pub const PACK: &str = "help.v1";

/// What was judged of one thing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Judged {
    pub judgment: String,
    /// It is his own, and still ahead.
    pub his: bool,
    /// The date that was read beside it is its own.
    pub dated: bool,
    /// The time that was read as the one to be reminded at is the time he asks for.
    pub reminded: bool,
    /// The answer he got holds already what he asked to be found out or done for it.
    pub given: bool,
    /// The task that is there already is this one.
    pub same: bool,
    /// What his words ask for, where they do.
    pub said: Option<HelpHow>,
    /// The offers, what fits best first.
    pub fits: Vec<HelpHow>,
    /// The times that can be offered, what suits best first.
    pub when: Vec<Slot>,
    /// Which of the kinds he was asked about before it is of, by the key it was given.
    pub kind: Option<String>,
}

/// The options of choice question `q`, the likeliest first; and the one that was chosen, where it is sure (`act` or better).
fn ranked(j: &Judgment, q: &str) -> (Vec<String>, Option<String>) {
    let Some(a) = j.answer(q) else {
        return Default::default();
    };
    let Answer::Choice {
        choice,
        probabilities,
        ..
    } = &a.answer
    else {
        return Default::default();
    };
    let mut all = probabilities.clone();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let sure = a.band.is_act().then(|| choice.clone());
    (all.into_iter().map(|(id, _)| id).collect(), sure)
}

impl Judged {
    pub fn of(j: &Judgment) -> Option<Self> {
        if !j.actionable() {
            return None;
        }
        let yes = |q: &str| j.answer(q).is_some_and(|a| a.band.acts_true());
        let (fits, _) = ranked(j, "fits");
        let (when, _) = ranked(j, "when");
        let given = yes("given");
        // What he has been given is neither asked for any more nor offered.
        let open = |h: &HelpHow| !given || !matches!(h, HelpHow::Look | HelpHow::Do);
        let named = |f: &String| HelpHow::named(f).filter(|h| open(h));
        Some(Self {
            judgment: j.id.clone(),
            his: yes("his"),
            dated: yes("dated"),
            reminded: yes("reminded"),
            given,
            same: yes("same"),
            said: ranked(j, "said").1.as_ref().and_then(named),
            fits: fits.iter().filter_map(named).collect(),
            when: when.iter().filter_map(|w| Slot::named(w)).collect(),
            kind: ranked(j, "kind").1.filter(|k| k != "none"),
        })
    }
}

/// Whether a judgment is `todo.v1`'s yes.
pub fn names_a_thing(j: &Judgment) -> bool {
    super::reads_as(j, TODO_PACK)
        && j.actionable()
        && j.answer(TODO).is_some_and(|a| a.band.acts_true())
}

impl JudgeService {
    /// Each of `things` judged, in its order; none for one that nobody answered for. A job of the daemon's: no turn waits
    /// for it, and what it reads is no request of the conversation.
    pub(crate) async fn judge_help(
        &self,
        session: &str,
        things: Vec<HelpInput>,
    ) -> Vec<Option<Judged>> {
        let none = |n: usize| vec![None; n];
        let n = things.len();
        let name = self.placed(PACK, session);
        if n == 0 || self.mode_for(&name, session).mode == PackMode::Off || self.jev_unreachable() {
            return none(n);
        }
        let (Some(pack), Ok(built)) = (self.pack(&name), self.built()) else {
            return none(n);
        };
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let scrub = ScrubWith(self.scrubber.clone());
        let mut asks = Vec::new();
        for thing in things {
            let Ok(state) = theseus_judge::prepare(&pack, &Input::Help(thing), &scrub) else {
                return none(n);
            };
            let put =
                theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()));
            let Ok(blob) = put else {
                return none(n);
            };
            let context = serde_json::json!({
                "session": session, "purpose": "live", "baseline": "none", "decision": "none",
                "blob": blob, "on_path_ms": 0,
            });
            let mode = self.ask_mode(&pack.name(), &context);
            let mut ask = Ask::new(pack.clone(), &state, mode, context);
            ask.id = Some(theseus_judge::new_id());
            asks.push(ask);
        }
        let ids: Vec<Option<String>> = asks.iter().map(|a| a.id.clone()).collect();
        let need = built.judge.inner().reserve_micros(&asks).unwrap_or(0);
        if !self.reserve(&today, need) {
            return none(n);
        }
        let total = std::time::Duration::from_secs(self.cfg.total_secs);
        let urgency = Urgency::live(total);
        let judged = built.judge.judge(DecisionPoint { asks, urgency }).await;
        let (mut spent, mut called, mut failed) = (0, false, false);
        for j in &judged {
            match &j.outcome {
                Outcome::Answered => called = true,
                Outcome::Failed { .. } => (called, failed) = (true, true),
                Outcome::Skipped { .. } => {}
            }
            spent += j.cost_micros.unwrap_or(0);
        }
        if failed {
            spent = spent.max(need);
        }
        self.budget.settle(&today, need, spent, called, failed);
        (ids.iter())
            .map(|id| {
                let j = judged.iter().find(|j| Some(&j.id) == id.as_ref())?;
                Judged::of(j)
            })
            .collect()
    }
}
