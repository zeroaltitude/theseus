//! `turn.replay` (theseus-pw1q.12): a past turn's first request, or the whole
//! turn, rebuilt and sent to another profile when the owner asks. Types only.

use serde::{Deserialize, Serialize};

/// `turn.replay`'s params. Refused when the turn's first request cannot be
/// rebuilt byte for byte; it names which part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TurnReplayParams {
    /// The turn's session (a turn id does not name it).
    pub session: String,
    pub turn: String,
    /// The profile the request is sent to.
    pub profile: String,
    /// The effort it runs at (`low` to `max`); the profile's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub effort: Option<String>,
    /// `first_loop` (the default): the turn's first request, no tool run; or
    /// `whole_turn`: the turn run again with its tools in L1 on a scratch
    /// copy of its directory, its writes discarded, the owner-facing tools
    /// stubbed (theseus-pw1q.20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub scope: Option<String>,
}

/// One reply: its text and the calls it asked
/// for (names only; a replay runs none).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplayReply {
    pub model: String,
    pub text: String,
    pub tool_calls: Vec<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TurnReplayResult {
    pub session: String,
    pub turn: String,
    /// The profile and model that answered.
    pub profile: String,
    pub effort: Option<String>,
    pub scope: String,
    /// The request's digest, which matched the original's.
    pub request_digest: String,
    pub original: ReplayReply,
    pub replay: ReplayReply,
    /// The replay's cost.
    pub cost_usd: f64,
    pub elapsed_ms: u64,
    /// What a `whole_turn` replay did beyond the reply: its loops, its tool
    /// calls, the paths it changed, and the deterministic comparison.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub whole: Option<WholeReplay>,
}

/// A program run that tests something: its words and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TestRun {
    pub argv: Vec<String>,
    /// Its exit status; none when it did not start or was ended by a signal.
    pub exit: Option<i32>,
}

/// One tool call of a whole-turn replay: what ran (`ran`), what returned a
/// recorded stub (`stub`: a tool that would reach the owner or the world),
/// and what the replay refused (`refused`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WholeCall {
    pub tool: String,
    /// `ran`, `stub`, `refused` (a policy's answer: the call was not allowed
    /// here) or `failed` (a program that could not run: its start, its
    /// deadline).
    pub how: String,
    /// A program's exit status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub exit: Option<i32>,
    /// Why a program did not run, in the words that were sent back to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
}

/// The deterministic half of a whole-turn comparison, where the turn has
/// one: whether the replay's test runs, changed paths and exit codes equal
/// the original's. `tests` is none when neither ran a test.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WholeSame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub tests: Option<bool>,
    pub files: bool,
    pub exits: bool,
}

/// What a `whole_turn` replay did (theseus-pw1q.20).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WholeReplay {
    /// Model calls made, and why the replay ended when a cap ended it
    /// (`loops`, `seconds`, `usd`).
    pub loops: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub capped: Option<String>,
    pub calls: Vec<WholeCall>,
    /// Paths (relative to the directory) the replay changed, and the
    /// original turn's.
    pub changed: Vec<String>,
    pub original_changed: Vec<String>,
    pub tests: Vec<TestRun>,
    pub original_tests: Vec<TestRun>,
    pub same: WholeSame,
    /// What the scratch tree could not be, or could not do: unrecorded
    /// programs in the original, paths left out of the copy.
    pub caveats: Vec<String>,
    /// Files and bytes in the scratch copy.
    pub scratch_files: u64,
    pub scratch_bytes: u64,
}
