//! `work.changes`: each change to Theseus in flight or just finished, and the stage it is at
//! (`docs/design/change-stages.md`). A stage is read from evidence (git, jobs, checks, the landing's book, the running
//! build), never from what a model says; where the record cannot say, it is `not_known`, with the reason.

use serde::{Deserialize, Serialize};

/// The stages, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChangeStage {
    Working,
    Building,
    Testing,
    InReview,
    /// What review `round` found is being fixed.
    Fixing,
    Ready,
    /// It was merged into a bundle of changes, a branch that is not main: built and tested there with the others.
    Integrating,
    /// The whole suite runs on that bundle.
    FullTest,
    Merging,
    /// Main holds it, and the running build does not.
    Merged,
    Installing,
    /// The running build's own commit contains it.
    Live,
    Failed,
    Stopped,
    /// The record cannot say: `note` has why.
    NotKnown,
}

impl ChangeStage {
    /// Nothing more happens to it by itself: shown for a day, below those in flight.
    pub fn is_over(self) -> bool {
        matches!(self, Self::Live | Self::Failed | Self::Stopped)
    }
}

/// Who or what a change waits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChangeWaits {
    Owner,
    Build,
    Review,
    /// Another change, or another task.
    Change,
    /// Somebody to land it.
    Landing,
    Install,
    /// A set time.
    Time,
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ChangeRow {
    /// Stable while the change is: a list's key.
    pub id: String,
    /// What it is, in plain words: its task's title, else its last commit's.
    pub title: String,
    pub stage: ChangeStage,
    /// Since when it is at that stage (unix ms), where the record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub waits: Option<ChangeWaits>,
    /// What it waits on, in words that follow "waits on".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub waits_on: Option<String>,
    /// Where it waits on the owner: the id of the entry of what waits for him (`task.list`'s `needs`) by which he answers it.
    /// A row waits on him by such an entry and never without one, so this list and that one cannot say two things.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ask: Option<String>,
    /// The review it is in, or whose findings are fixed, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub round: Option<u32>,
    /// What is not known, or why it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    /// The session that works on it, or did last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub branch: Option<String>,
    /// Its last commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub commit: Option<String>,
}

/// `work.changes`' answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WorkChangesResult {
    /// Those in flight, the one that moved last first.
    pub in_flight: Vec<ChangeRow>,
    /// Live, failed or stopped in the last 24 hours, newest first.
    pub finished: Vec<ChangeRow>,
    /// The running build's commit; none when the build does not name one, and then no change is known to be live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub running: Option<String>,
    /// What could not be read, in words: the lists may lack something for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
}
