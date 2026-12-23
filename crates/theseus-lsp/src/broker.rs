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

/// The client's notice, to a broker whose server reads a view ([`Hello::view`]), that a file of the root is not there in
/// the checkout it asks about (`{uri, gone: true}`), or is again (`gone: false`) (issue 154). The broker takes it out of
/// the view, or puts it back, and tells the server; it never reaches the root itself.
pub const GONE: &str = "theseusLspd/gone";

/// The broker's notice of what it says of itself now ([`Hello`]), to the client attached: its server was started again to give
/// its memory back, or is warm once more (issue 159). The client's documents are open in the new server already.
pub const NOW: &str = "theseusLspd/now";

const KNOWS_NOW: &str = "knowsNow";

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
        json!({ KEY: { "root": self.root, KNOWS_NOW: true } })
    }

    /// Whether the client that sent these params takes [`NOW`]: the broker rests no server under one that does not, since
    /// that one would take the last server's answers for the new one's.
    pub fn knows_now(params: &Value) -> bool {
        let of = params.get("initializationOptions").and_then(|o| o.get(KEY));
        of.and_then(|k| k.get(KNOWS_NOW)) == Some(&Value::Bool(true))
    }

    /// The one `initialize`'s params carry.
    pub fn read(params: &Value) -> Option<Self> {
        let v = params.get("initializationOptions")?.get(KEY)?;
        serde_json::from_value(v.clone()).ok()
    }
}

/// Where a server's installed packages are: a Python environment, a `node_modules` (issue 154).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Found {
    /// The root's own, or those of a folder above it in its checkout.
    #[default]
    Own,
    /// The main checkout's, for a git worktree that has none: a package only this worktree names is not among them.
    Borrowed,
    /// None was found: an import of a package cannot be resolved, whoever wrote it.
    None,
}

/// What a Python or TypeScript broker found of its project's installed packages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Packages {
    pub found: Found,
    pub at: Option<PathBuf>,
    /// What an answer says of them, in one line; empty for a project's own.
    pub say: String,
    /// The project's own import roots, where the broker named them to the server.
    pub roots: Vec<PathBuf>,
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
    /// Since when it rests: ended and started again small after nobody asked it for a while, and not asked since (issue 159).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_since_ms: Option<u64>,
    /// How often it has rested since the broker started.
    pub rests: u64,
    /// The server reads a view of the root, a tree of the broker's own: a document opened where the root has no file is a
    /// file there, and one said to be [`GONE`] is not (issue 154).
    pub view: bool,
    /// Where its installed packages are, for a Python or TypeScript server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packages: Option<Packages>,
}

impl Hello {
    /// The one an `initialize` result carries.
    pub fn read(result: &Value) -> Option<Self> {
        serde_json::from_value(result.get(KEY)?.clone()).ok()
    }
}

/// The request a client sends the hub (`theseus-lspd --hub`, issue 144): which language, on which workspace root. The
/// hub answers with a [`Served`], starting a broker for it if none runs, or refuses with [`HUB_REFUSED`].
pub const HUB_SERVE: &str = "theseusLspd/hubServe";

/// The request that asks the hub for its [`HubStatus`].
pub const HUB_STATUS: &str = "theseusLspd/hubStatus";

/// The hub's refusal: not a folder it serves, a language it has no server for, or past its memory budget.
pub const HUB_REFUSED: i64 = -32052;

/// The hub started a broker for the ask and it did not come up (issue 145): its words say how it ended (its unit's or its
/// process's exit, and the first lines of its journal or error output). Unlike a refusal, the same ask may be made again.
pub const HUB_FAILED: i64 = -32053;

/// What a client asks the hub for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubAsk {
    /// The language, as the hub's config names it (`rust`, `python`, `typescript`).
    pub language: String,
    /// The workspace root, absolute.
    pub root: PathBuf,
}

/// The hub's answer: where the broker for it is reached.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Served {
    /// The broker's socket.
    pub socket: PathBuf,
    /// Its name (`<language>-<a hash of the root>`).
    pub name: String,
    /// Started for this request, not running before.
    pub started: bool,
}

/// One broker the hub runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HubBroker {
    pub name: String,
    pub language: String,
    pub root: PathBuf,
    pub socket: PathBuf,
    /// Its memory limit, in MiB.
    pub memory_max_mib: u64,
    pub started_at_ms: u64,
    /// When a request last reached it, as the hub last saw.
    pub active_at_ms: u64,
}

/// What the hub says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HubStatus {
    pub version: String,
    /// The folders it serves.
    pub serves: Vec<PathBuf>,
    pub memory_budget_mib: u64,
    pub idle_secs: u64,
    pub brokers: Vec<HubBroker>,
}

/// The longest a hub may take to answer: a broker's start, its server's `initialize` included.
pub const HUB_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// One request to the hub at `socket`, and its answer: a result, or the hub's error (its code and words). A connection
/// that fails is an `Err` of its own kind, in words.
pub async fn hub_request(
    socket: &std::path::Path,
    method: &str,
    params: Value,
    within: std::time::Duration,
) -> Result<Result<Value, (i64, String)>, String> {
    use tokio::io::BufReader;
    let ask = async {
        let stream = tokio::net::UnixStream::connect(socket)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => "no such socket".to_string(),
                std::io::ErrorKind::ConnectionRefused => "nothing answers on it".to_string(),
                _ => e.to_string(),
            })?;
        let (r, mut w) = stream.into_split();
        let body = crate::jsonrpc::request(1, method, params);
        crate::framing::write_message(&mut w, body.to_string().as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut r = BufReader::new(r);
        let msg = crate::framing::read_message(&mut r, 1 << 20)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("the hub closed the connection without an answer")?;
        let v: Value = serde_json::from_slice(&msg).map_err(|e| e.to_string())?;
        if let Some(e) = v.get("error") {
            let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
            let words = e
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            return Ok(Err((code, words)));
        }
        Ok(Ok(v.get("result").cloned().unwrap_or(Value::Null)))
    };
    tokio::time::timeout(within, ask)
        .await
        .map_err(|_| format!("no answer within {} s", within.as_secs()))?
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
