//! Who this Theseus is to another (372): `identity.get`, the public half of its identity, and `identity.prove`, which
//! shows that it holds the private one. `docs/design/identity.md`.

use serde::{Deserialize, Serialize};

/// The identity as health says it: no key, since health is asked every two seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentityHealth {
    /// `ready`; `broken`, with why: a key is there and is not used; `none`, with why.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
    /// The algorithms' names, and the short fingerprint without its gaps.
    #[serde(default)]
    pub id: String,
    /// The short fingerprint, for two people to compare: its 128 bits in eight groups of four.
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub made_at_ms: u64,
    /// What this server is called among others (375, `[server] name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    /// Why no other server is told that name, or paired with this one: it has none, or the name is kept for another key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub name_lacks: Option<String>,
    /// Why it was made: `first`; `restored`, this state knew another one and no key came with it; `moved`, the key that
    /// was here was made on another machine.
    #[serde(default)]
    pub origin: String,
    /// The id this state had before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub before: Option<String>,
}

/// One of the identity's public keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentityKey {
    pub algorithm: String,
    /// The raw key, base64.
    pub public: String,
    /// The same as a line for ssh, for an algorithm ssh knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ssh: Option<String>,
}

/// `identity.get`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentityGetResult {
    pub identity: IdentityHealth,
    /// The whole fingerprint, over every key together: 256 bits, hex. A program compares this one.
    pub sha256: String,
    pub keys: Vec<IdentityKey>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentityProveParams {
    /// The caller's own random word: 16 to 128 letters, digits and `+/=_-`.
    pub nonce: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentitySignature {
    pub algorithm: String,
    /// The raw signature, base64.
    pub signature: String,
    /// The same as `ssh-keygen -Y verify` reads it, for an algorithm ssh knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ssh: Option<String>,
}

/// `identity.prove`. It counts only when every signature holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IdentityProveResult {
    pub id: String,
    pub nonce: String,
    /// What the signatures are for, which is in what they sign.
    pub namespace: String,
    pub signatures: Vec<IdentitySignature>,
}
