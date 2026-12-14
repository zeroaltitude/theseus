//! `[self.sealed]`, retired (issue 124): the sealed holdout sets are gone (no set was ever written, so they
//! scored nothing). Every key the section had (`dir`, `every_branch`, `item_usd`, `drift_every_days`) and the
//! older `[self] sealed_dir` are in `retired_keys::RETIRED`, so a settings file that still names one loads with
//! its warning. The section itself still parses (empty once those keys are taken out), so an unknown key in it
//! still fails the load, as in every section.

use serde::{Deserialize, Serialize};

/// `[self.sealed]`: empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfSealedConfig {}

impl SelfSealedConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
