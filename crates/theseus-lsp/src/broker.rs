//! What a client and the broker (`theseus-lspd`, issue 143) say to each other beside ordinary LSP: one object, under
//! [`KEY`], in `initialize`'s options (the client: [`Attach`]) and in its answer (the broker: [`Hello`]), and one
//! request, [`STATUS`], answered with the same [`Hello`] at any time, to a connection that never attaches too.
//!
//! The broker holds one warm language server for one project root behind a unix socket and takes one client at a time.
//! A client says which root it wants; a broker of another root refuses it ([`WRONG_ROOT`]), and one that has a client
//! refuses a second ([`BUSY`]).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The name of the broker's object in `initializationOptions` and in `initialize`'s result.
pub const KEY: &str = "theseusLspd";

/// The request that asks for the broker's [`Hello`] now. The broker answers it itself.
pub const STATUS: &str = "theseusLspd/status";

/// The broker's notice that the server asked its client to throw away pulled diagnostics
/// (`workspace/diagnostic/refresh`, which the broker answers itself).
pub const REFRESH: &str = "theseusLspd/refresh";

/// The error a second client gets while the broker has one.
pub const BUSY: i64 = -32050;

/// The error a client gets whose root is not the broker's (or that names none).
pub const WRONG_ROOT: i64 = -32051;

/// What a client asks for when it attaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attach {
    /// The project root the client believes this broker serves.
    pub root: PathBuf,
}

impl Attach {
    /// `initializationOptions` that carry it.
    pub fn options(&self) -> Value {
        json!({ KEY: self })
    }

    /// The one `initialize`'s params carry.
    pub fn read(params: &Value) -> Option<Self> {
        let v = params.get("initializationOptions")?.get(KEY)?;
        serde_json::from_value(v.clone()).ok()
    }
}

/// What the broker says of itself and its server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hello {
    /// The broker's own version, which moves only when the broker changes.
    pub version: String,
    /// The served entry's name (its config file's).
    pub name: String,
    /// The language server's command.
    pub command: Vec<String>,
    pub root: PathBuf,
    /// A short hash of the server's command and settings.
    pub settings_hash: String,
    pub started_at_ms: u64,
    /// The server has loaded the project; false while it still loads.
    pub ready: bool,
    /// Ready, or loading, since when.
    pub since_ms: u64,
    /// The clients' requests passed to the server since its start.
    pub requests: u64,
    pub pid: Option<u32>,
    pub memory_kib: Option<u64>,
    /// The server reports readiness with `experimental/serverStatus`.
    pub expects_status: bool,
    /// The progress token prefix of the server's check after a save; none when no such check is configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_token: Option<String>,
    /// The server's own last word on its health (`experimental/serverStatus`), when it is not "ok".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
}

impl Hello {
    /// The one an `initialize` result carries.
    pub fn read(result: &Value) -> Option<Self> {
        serde_json::from_value(result.get(KEY)?.clone()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attach_and_the_hello_read_back_as_written() {
        let a = Attach {
            root: "/srv/ledger".into(),
        };
        let params = json!({ "initializationOptions": a.options() });
        assert_eq!(Attach::read(&params), Some(a));
        assert_eq!(Attach::read(&json!({ "initializationOptions": {} })), None);
        let h = Hello {
            version: "1.0.0".into(),
            ready: true,
            pid: Some(7),
            check_token: Some("check/".into()),
            ..Hello::default()
        };
        let result = json!({ "capabilities": {}, KEY: h });
        assert_eq!(Hello::read(&result), Some(h));
        // A field a later broker adds, or an older one lacks, is no failure.
        let odd = json!({ KEY: { "version": "9", "later": true } });
        assert_eq!(Hello::read(&odd).map(|h| h.version), Some("9".into()));
    }
}
