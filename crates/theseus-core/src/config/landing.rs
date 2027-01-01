//! `[landing]`: where finished work on Theseus himself lands, and whether it is installed (`crate::landing`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LandingConfig {
    /// A clone of the project, which nobody works in: its `remote`'s main is what moves. Without it there is no `work.land`.
    pub repo: Option<String>,
    /// The remote that main is read from and pushed to; `origin` when unset.
    pub remote: Option<String>,
    /// Install what landed, where the service runs a build that the administrator's helper put in.
    pub install: bool,
    /// The lock on main, which whoever lands by hand takes too; one of its own when unset.
    pub lock: Option<String>,
    /// The free space that builds leave on every disk they write to, in GB: under it, finished build folders go.
    pub min_free_gb: u64,
}

impl Default for LandingConfig {
    fn default() -> Self {
        Self {
            repo: None,
            remote: None,
            install: false,
            lock: None,
            min_free_gb: 40,
        }
    }
}
