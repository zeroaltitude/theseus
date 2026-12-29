//! A builder's finished branch, handed in to be put before the owner as one card (build 307, `docs/design/handed-in.md`).

use serde::{Deserialize, Serialize};

/// `self.hand_in`'s params, and the one file `theseus self hand-in` reads. Handing in proves nothing: it asks for a card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SelfHandInParams {
    /// What the branch is called: small letters, digits, `-` and `/`. Handing in another commit by the same name takes the
    /// place of the one that waits.
    pub name: String,
    /// The commit to be merged, whole.
    pub commit: String,
    /// The commits, as a git bundle in base64. With none, they are fetched from `branch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub bundle: Option<String>,
    /// The pushed branch of the project that holds the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub branch: Option<String>,
    /// The change in a line.
    pub title: String,
    /// What it does, for the owner, in a few plain sentences.
    pub what: String,
    /// What the card opens with: what changes for the owner, and why it matters to him. One or two plain sentences each, with no
    /// path, id or name from the code. Both or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub what_changes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why_it_matters: Option<String>,
    /// Each guarded file it changes, in plain words.
    #[serde(default)]
    pub guarded: Vec<GuardedWords>,
    /// What was tested, and how it came out.
    pub tests: String,
    /// Who reviewed it, and what they said.
    pub review: String,
    /// The builder's whole report. It is kept, and is not on the card.
    pub report: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub from_job: Option<String>,
}

/// One guarded file, and what the change does to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct GuardedWords {
    pub path: String,
    pub words: String,
}

/// `self.hand_in`'s answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SelfHandInResult {
    pub name: String,
    pub commit: String,
    /// Whether his press takes a code: something guarded is not signed.
    pub code: bool,
    pub words: String,
}

/// `self.handed`'s params.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SelfHandedParams {}

/// `self.handed`'s answer: what was handed in, newest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SelfHandedResult {
    pub handed: Vec<HandedView>,
}

/// One branch that was handed in, and how it stands.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HandedView {
    pub name: String,
    pub commit: String,
    pub title: String,
    pub by: String,
    pub at_ms: u64,
    /// `waits`, `agreed`, `merged`, `no`, `refused` or `replaced`.
    pub state: String,
    pub words: String,
}
