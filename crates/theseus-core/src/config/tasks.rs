//! `[tasks]` (issue 73, Phase 2): how the owner's yes to work that outlasts a
//! turn is pursued. Every key has a default.
//!
//! - `pursue`: the pursuit (on by default). `task_create` with `pursue: true`
//!   and the owner's yes quoted (`approval`) opens a task that the harness
//!   drives turn after turn until it is done, fails, the owner stops it, or it
//!   waits on one named question to him (`pursuit.rs`). Off, `task_create`
//!   refuses `pursue`, and tasks report once, as before.
//! - `notes_usd_per_day`: what putting your messages into tasks may spend a
//!   local day (issue 167; 0.25): a small model words what the judge says you
//!   mentioned. 0 turns it off: nothing you mention becomes a task by itself.
//! - `notes_profile`: the profile whose model words them; unset, Jev chooses.

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksConfig {
    #[serde(default = "default_pursue")]
    pub pursue: bool,
    /// Whether a task that is Theseus's to do starts by itself (issue 167).
    #[serde(default)]
    pub start: Start,
    /// What wording the things he mentions may spend a local day; 0: they are not listened for.
    #[serde(default = "default_notes")]
    pub notes_usd_per_day: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_profile: Option<String>,
}

/// When a task that is Theseus's starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    /// As soon as the owner's word for it is there and nothing holds it.
    Auto,
    /// When he presses "Have Theseus do it", each time.
    #[default]
    Ask,
}

fn default_pursue() -> bool {
    true
}

fn default_notes() -> f64 {
    0.25
}

impl Default for TasksConfig {
    fn default() -> Self {
        Self {
            pursue: default_pursue(),
            start: Start::default(),
            notes_usd_per_day: default_notes(),
            notes_profile: None,
        }
    }
}

impl TasksConfig {
    pub fn auto(&self) -> bool {
        self.start == Start::Auto
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether what he mentions becomes a task.
    pub fn listens(&self) -> bool {
        self.notes_usd_per_day > 0.0
    }

    pub fn validate(&self) -> Result<()> {
        if !(self.notes_usd_per_day.is_finite() && self.notes_usd_per_day >= 0.0) {
            anyhow::bail!(
                "[tasks] notes_usd_per_day is dollars a day, 0 or more (0 listens for no tasks)"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pursuit_is_on_by_default() {
        let c = TasksConfig::default();
        assert!(c.pursue, "issue 73, Phase 2");
        assert!(c.is_default() && c.validate().is_ok());
        let off: TasksConfig = toml::from_str("pursue = false").unwrap();
        assert!(!off.pursue && !off.is_default());
        assert!(toml::from_str::<TasksConfig>("pursuit = true").is_err());
        assert!(c.listens());
        let deaf: TasksConfig = toml::from_str("notes_usd_per_day = 0").unwrap();
        assert!(!deaf.listens() && deaf.validate().is_ok());
        let wrong: TasksConfig = toml::from_str("notes_usd_per_day = -1").unwrap();
        assert!(wrong.validate().is_err());
    }
}
