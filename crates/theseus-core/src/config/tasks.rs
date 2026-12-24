//! `[tasks]` (issue 73, Phase 2): how the owner's yes to work that outlasts a
//! turn is pursued. Every key has a default.
//!
//! - `pursue`: the pursuit (on by default). `task_create` with `pursue: true`
//!   and the owner's yes quoted (`approval`) opens a task that the harness
//!   drives turn after turn until it is done, fails, the owner stops it, or it
//!   waits on one named question to him (`pursuit.rs`). Off, `task_create`
//!   refuses `pursue`, and tasks report once, as before.

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksConfig {
    #[serde(default = "default_pursue")]
    pub pursue: bool,
    /// Whether a task that is Theseus's to do starts by itself (issue 167).
    #[serde(default)]
    pub start: Start,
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

impl Default for TasksConfig {
    fn default() -> Self {
        Self {
            pursue: default_pursue(),
            start: Start::default(),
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

    pub fn validate(&self) -> Result<()> {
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
    }
}
