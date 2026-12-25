//! The language servers (issue 143), as health's `lsp` block shows them: each
//! one the config names, whether it was reached or not. Theseus starts none;
//! each is a service of the machine's behind a socket.

use serde::{Deserialize, Serialize};

/// One configured language server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LspServerStatus {
    /// Its name in the config (`[lsp.servers.<name>]`).
    pub server: String,
    /// The project root it serves.
    pub root: String,
    /// The socket it is reached at.
    #[serde(default)]
    pub address: String,
    /// `not asked` (nothing needed it yet), `loading` (reached, still loading
    /// its project), `ready`, `resting` (idle, so started again small: the
    /// next question is answered, and is slow), `dropped` (its connection ended; the next call
    /// connects once more), `absent` (it could not be reached, and is asked
    /// again at a call a minute or more later), or `not used` (this daemon does
    /// not ask it until it restarts, with `why`). A hub's workspace may also be
    /// `refused` (the hub does not serve it; kept until the daemon restarts)
    /// or `failed` (its server did not start; asked again later), with `why`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub pid: Option<u32>,
    /// When the server started; for one that is `absent`, when it was found
    /// so; for a `dropped` one, when it was connected to. In Unix ms, 0 when
    /// not asked.
    pub since_ms: u64,
    /// The resident memory of its process group, read when health is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub memory_kib: Option<u64>,
    /// Requests the tools sent it over this connection.
    #[serde(default)]
    pub requests: u64,
    /// The edit results that carried its diagnostics (L3).
    #[serde(default)]
    pub edit_blocks: u64,
    /// The version of the broker that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub broker: Option<String>,
    /// Why it is absent or not used, or why its connection ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
}
