//! `[signing]` (issue 79, line 4): the key a masked shell job may sign with through the daemon's
//! signing door, and the `[secrets]` entry of its passphrase, which the daemon presets into
//! gpg-agent itself. Unset by default: no door, so a job's `git commit -S` cannot reach the owner's
//! gpg-agent, which the light mask hides. What the daemon does with it is `crate::signing`'s.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// `[signing]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigningConfig {
    /// The signing key's whole fingerprint (40 or 64 hex digits). Set: every masked shell job gets
    /// the signing door, through which it can have this key, and no other, sign. Unset: no door.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The `[secrets]` entry holding the key's passphrase. Set: the daemon presets it into
    /// gpg-agent once it serves, and again whenever a signature through the door finds the key
    /// locked; it goes to the agent and nowhere else. Unset: a job signs only while the owner's own
    /// unlock holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

impl SigningConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Whether `k` is a whole fingerprint: 40 hex digits (v4) or 64 (v5 and v6).
pub fn is_fingerprint(k: &str) -> bool {
    (k.len() == 40 || k.len() == 64) && k.chars().all(|c| c.is_ascii_hexdigit())
}

impl crate::config::Config {
    /// `[signing]`: a whole fingerprint; a passphrase names a `[secrets]` entry, comes with the key
    /// it unlocks, and no `[broker]` entry hands it to a program.
    pub(crate) fn validate_signing(&self) -> Result<()> {
        if let Some(k) = &self.signing.key {
            if !is_fingerprint(k) {
                bail!(
                    "signing.key = {k:?}: give the signing key's whole fingerprint, 40 (or 64) hex \
                     digits with no spaces, as the fpr line of `gpg --list-secret-keys \
                     --with-colons` prints it"
                );
            }
        }
        let Some(name) = &self.signing.passphrase else {
            return Ok(());
        };
        if name.trim().is_empty() {
            bail!("signing.passphrase is empty: name a [secrets] entry, or leave the key out");
        }
        if self.signing.key.is_none() {
            bail!(
                "signing.passphrase is set and signing.key is not: name the key the passphrase \
                 unlocks, by its whole fingerprint"
            );
        }
        if !self.secrets.contains_key(name) {
            bail!(
                "signing.passphrase = {name:?} names no [secrets] entry: add one that holds the \
                 passphrase, such as {name} = \"op://<vault>/<item>/password\""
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
                "[broker] names the signing passphrase {name:?}: it goes to gpg-agent alone, never \
                 to a program's environment, so the grant is refused"
            );
        }
        Ok(())
    }
}
