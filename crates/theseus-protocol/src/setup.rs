//! A setup's plan, as `theseus lsp setup` and `theseus self setup` both print it (issue 168): most people set Theseus up
//! through the agent they already have, so a setup says what it would do before it does it, in words and as JSON, and
//! says which steps are the person's own.
//!
//! The same three ways on every setup:
//!
//! - `--plan` looks, prints the plan and changes nothing; with `--json`, as a [`SetupPlan`];
//! - `--do DIGEST` does that plan with no question. It looks again first, and where the plan is no longer the one of
//!   that digest it changes nothing and says so;
//! - with neither, at a terminal, the person is shown the plan and asked.
//!
//! A step in [`StepState::Yours`] is never done by `--do`: it carries the words for the person, the one command they run
//! where there is one, and how to see that it is done. No plan holds a secret: a key is named by its reference.
//!
//! The exit status: 0 everything that could be done is, 2 nothing was changed (a no, or another plan now), 3 what is left
//! is the person's own, 1 a step failed.

use serde::{Deserialize, Serialize};

/// How a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// It is there: nothing is done.
    Done,
    /// The setup does it after a yes.
    ToDo,
    /// The person's own: a key, root's password, a cost, letting it loose, something in the way.
    Yours,
}

/// What the person does for a step of their own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yours {
    /// The words to pass on to them, whole.
    pub say: String,
    /// The one command they run, where there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// How to see that it is done.
    pub check: String,
    /// Nothing can be done before it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
}

/// One step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStep {
    /// Its short name, the same on every machine: `clone`.
    pub id: String,
    pub state: StepState,
    /// What it is, and for one to do, exactly what doing it changes.
    pub does: String,
    /// What was seen on this machine now (free space, a version). It may differ at the next look, and is no part of the
    /// digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
    /// For [`StepState::Yours`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yours: Option<Yours>,
}

impl SetupStep {
    pub fn new(id: &str, state: StepState, does: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            state,
            does: does.into(),
            found: None,
            yours: None,
        }
    }

    pub fn yours(id: &str, does: impl Into<String>, yours: Yours) -> Self {
        Self {
            yours: Some(yours),
            ..Self::new(id, StepState::Yours, does)
        }
    }

    #[must_use]
    pub fn found(mut self, found: impl Into<String>) -> Self {
        self.found = Some(found.into());
        self
    }
}

/// The plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupPlan {
    /// Which setup: `lsp`, `self`.
    pub setup: String,
    /// What `--do` takes: the digest of the steps, without what was seen in passing.
    pub digest: String,
    pub steps: Vec<SetupStep>,
}

impl SetupPlan {
    pub fn new(setup: &str, steps: Vec<SetupStep>) -> Self {
        // FNV-1a: it tells one plan from another; it guards against nobody.
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        let mut add = |bytes: &[u8]| {
            for b in bytes {
                h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
            }
        };
        add(setup.as_bytes());
        for s in &steps {
            let fixed = SetupStep {
                found: None,
                ..s.clone()
            };
            add(&[0]);
            add(&serde_json::to_vec(&fixed).unwrap_or_default());
        }
        Self {
            setup: setup.into(),
            digest: format!("{h:016x}"),
            steps,
        }
    }

    pub fn in_state(&self, state: StepState) -> impl Iterator<Item = &SetupStep> {
        self.steps.iter().filter(move |s| s.state == state)
    }

    /// Whether a step of the person's own comes before anything can be done.
    pub fn blocked(&self) -> bool {
        self.in_state(StepState::Yours)
            .any(|s| s.yours.as_ref().is_some_and(|y| y.first))
    }

    /// The plan in words, one step a line, as a terminal shows it.
    pub fn words(&self) -> Vec<String> {
        self.steps
            .iter()
            .map(|s| {
                let mark = match s.state {
                    StepState::Done => "ok",
                    StepState::ToDo => "to do",
                    StepState::Yours => "yours",
                };
                let found = s
                    .found
                    .as_ref()
                    .map(|f| format!(" ({f})"))
                    .unwrap_or_default();
                format!(
                    "  {mark:<7} {}{found}",
                    s.does.replace('\n', "\n          ")
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_is_of_what_would_be_done_and_not_of_what_was_seen_in_passing() {
        let plan = |free: &str, does: &str| {
            SetupPlan::new(
                "self",
                vec![
                    SetupStep::new("machine", StepState::Done, "this machine").found(free),
                    SetupStep::new("clone", StepState::ToDo, does),
                ],
            )
        };
        let a = plan("212 GB free", "clone into /a");
        assert_eq!(a.digest, plan("209 GB free", "clone into /a").digest);
        assert_ne!(a.digest, plan("212 GB free", "clone into /b").digest);
        assert_eq!(a.digest.len(), 16);
        assert_eq!(a.words()[0], "  ok      this machine (212 GB free)");
    }

    #[test]
    fn it_reads_back_as_json_and_a_step_of_the_persons_own_may_block() {
        let mut y = Yours {
            say: "Open the page.".into(),
            run: Some("theseus self setup".into()),
            check: "the step `key` is done".into(),
            first: false,
        };
        let plan = |y: &Yours| {
            SetupPlan::new(
                "self",
                vec![SetupStep::yours("key", "a GitHub key", y.clone())],
            )
        };
        let p = plan(&y);
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["steps"][0]["state"], "yours");
        assert_eq!(serde_json::from_value::<SetupPlan>(v).unwrap(), p);
        assert!(!p.blocked());
        y.first = true;
        assert!(plan(&y).blocked());
    }
}
