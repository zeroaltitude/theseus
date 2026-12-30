//! `[sudo]` (lane D, the sudo tool): the one setting of `proc.sudo`, the
//! `[secrets]` entry that holds the password sudo asks for. Unset by default:
//! sudo then runs with `-n`, so only a command the sudoers file lets run
//! without a password runs, and the result says how to name one. What the
//! tool does with it is `crate::sudo`'s.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::policy::Posture;

/// `[sudo]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SudoConfig {
    /// The `[secrets]` entry holding the password sudo asks for. It goes to
    /// `sudo -v` on its standard input and nowhere else; the command runs
    /// after it with no input (`crate::sudo::CHECK_THEN_RUN`). Unset: sudo
    /// runs with `-n`, and a command that needs a password is refused by sudo
    /// itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl SudoConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl crate::config::Config {
    /// `[sudo]`, and `proc.sudo`'s line in `[policy.tools]`: `notify` or
    /// `approve`, never `open`, since the owner is always told; a password names
    /// a `[secrets]` entry that no `[broker]` entry hands to a program.
    pub(crate) fn validate_sudo(&self) -> Result<()> {
        if let Some(p) = self
            .policy
            .tools
            .get(crate::sudo::TOOL)
            .filter(|p| **p == Posture::Open)
        {
            bail!(
                "policy.tools.\"{}\" = \"{}\": a command run as root is always told to the owner; \
                 say \"notify\" (it runs and tells) or \"approve\" (it asks first)",
                crate::sudo::TOOL,
                p.as_str()
            );
        }
        let Some(name) = &self.sudo.password else {
            return Ok(());
        };
        if name.trim().is_empty() {
            bail!("sudo.password is empty: name a [secrets] entry, or leave the key out");
        }
        if !self.secrets.contains_key(name) {
            bail!(
                "sudo.password = {name:?} names no [secrets] entry: add one that holds the \
                 password, such as {name} = \"op://<vault>/<item>/password\""
            );
        }
        let handed = self.broker.secrets.contains_key(name)
            || self
                .broker
                .programs
                .values()
                .any(|p| p.env.values().any(|s| s == name));
        if handed {
            bail!(
                "[broker] names the sudo password {name:?}: it goes to sudo alone, never to a \
                 program's environment, so the grant is refused"
            );
        }
        Ok(())
    }
}
