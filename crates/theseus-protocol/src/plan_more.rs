//! What a task has beside its record (issue 157): priority, a start, notes, links, and what a project lets Theseus take by
//! itself. A stored `TaskRecord` keeps its shape; this is a payload of its own (META `plan.more:<task>`), written in the
//! frame of the act that changes it and given back by the same undo. **A new thing a task has goes in here.**

use serde::{Deserialize, Serialize};

use crate::help::{Found, Help};

/// The most links a task holds.
pub const MAX_LINKS: usize = 20;
/// The longest notes, in characters.
pub const MAX_NOTES: usize = 8000;

/// How soon he wants it, where he says so: three steps, and none. What says nothing goes as `Normal`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    First,
    #[default]
    Normal,
    Later,
}

impl Priority {
    pub const ALL: [Priority; 3] = [Priority::First, Priority::Normal, Priority::Later];

    /// As he reads it, and as a call says it.
    pub fn word(self) -> &'static str {
        match self {
            Priority::First => "first",
            Priority::Normal => "normal",
            Priority::Later => "later",
        }
    }

    /// `first`, `normal`, `later`; none for another word.
    pub fn named(s: &str) -> Option<Priority> {
        let s = s.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.word() == s)
    }
}

/// Work that lives elsewhere: an address, and what it is called. It is never a copy.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLink {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
}

/// That Theseus takes a project's next task by itself: how many at once, and how much for all of it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Takes {
    /// Which budget it is: each one he gives has its own account.
    pub id: String,
    /// For every task it takes, together.
    pub budget_micros: u64,
    pub at_once: u32,
    /// When he said so.
    pub at_ms: u64,
}

/// The running task or panel that he gave a task to: it does it beside its own work.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    /// The run's session, or the panel's id.
    pub to: String,
    /// What it was called then.
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub panel: bool,
    /// When he gave it; 0 in a list of whom he can give one to.
    pub at_ms: u64,
}

impl Given {
    /// `“Paint the buoys”`, `the panel “Reef survey”`.
    pub fn said(&self) -> String {
        match self.panel {
            true => format!("the panel \u{201c}{}\u{201d}", self.name),
            false => format!("\u{201c}{}\u{201d}", self.name),
        }
    }
}

/// `project.takers`: the running tasks and panels that a task of his can be given to. The owner in person.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TakersParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TakersResult {
    /// The newest first.
    pub takers: Vec<Given>,
}

/// What a task has beside its record.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanMore {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub priority: Option<Priority>,
    /// Not before then, unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub start_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<PlanLink>,
    /// Of a project alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub takes: Option<Takes>,
    /// What Theseus does about it, where that was ever said or asked; of a project, what comes into it starts with this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub help: Option<Help>,
    /// What looking into it found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub found: Option<Found>,
    /// The running task or panel that does it, where he gave it to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub given: Option<Given>,
}

impl PlanMore {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What an act changes of it: a field that is absent stays as it is. It is flattened into an edit's patch and into an add.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MorePatch {
    /// `first`, `normal`, `later`, or `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub priority: Option<String>,
    /// Not before then, in `wake.at`'s words, or `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub start: Option<String>,
    /// Its notes, whole; empty clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub notes: Option<String>,
    /// Its links, replacing the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub links: Option<Vec<PlanLink>>,
    /// What Theseus does about it: `keep` (nothing, and lets go of the others), `remind`, `look`; or `none` of a project. That
    /// it does it is `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub help: Option<String>,
    /// When he is reminded, in `wake.at`'s words, or `due` for its own date; it says `remind` by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub remind: Option<String>,
}

impl MorePatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `project.links`: how each link of a task stands now, asked where it lives.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LinksParams {
    /// The task, by its id or the end of it.
    pub id: String,
}

/// How a link stands where it lives.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkState {
    pub url: String,
    /// What it is called there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    /// `open`, `closed`, `merged`, `draft`; absent for what has no state, or where nobody could say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub state: Option<String>,
    /// Why it could not be asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why_not: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LinksResult {
    pub links: Vec<LinkState>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A priority is one of three words, and the order of the three is the order they are drawn in.
    #[test]
    fn a_priority_is_one_of_three_words() {
        assert_eq!(Priority::named(" First "), Some(Priority::First));
        assert_eq!(Priority::named("p1"), None);
        assert!(Priority::First < Priority::Normal && Priority::Normal < Priority::Later);
        for p in Priority::ALL {
            assert_eq!(serde_json::to_value(p).unwrap(), p.word());
        }
    }

    /// Nothing said is nothing on the wire, and an old payload with less in it reads.
    #[test]
    fn what_is_not_said_is_left_out() {
        assert_eq!(serde_json::to_string(&PlanMore::default()).unwrap(), "{}");
        let m: PlanMore = serde_json::from_str(r#"{"priority":"later"}"#).unwrap();
        assert_eq!(m.priority, Some(Priority::Later));
        assert!(m.links.is_empty() && !m.is_empty());
    }
}
