//! What answered (build 263, item 7): every `lsp.*` and `code.*` result's `meta.server_state`
//! says which server it was (the board's name for it, and its own name and version as its
//! `initialize` answer gave them, `server_info`), the root it serves, and how fresh it was: its
//! index `ready` or still `loading` (`not started` when no server is up for the call's file), and
//! the call's file's diagnostics `fresh` (the last list the server pushed is for the file's open
//! version), `stale` (it is for an older one), `unversioned` (a server that gives no versions),
//! or `none` (none pushed: a pull server's lists are asked for by `lsp_diagnostics` and edits).
//! An edit's block says its own freshness (`meta.lsp.freshness`), which this one repeats. So the
//! ledger can tell why two answers differ on replay (the audit's determinism risk).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_tools::ToolCtx;

use super::{lock, Board, Live};

impl crate::toolrun::ToolRuntime {
    /// `run_inproc`'s stamp on an `lsp.*` or `code.*` call's result: `meta.server_state`.
    pub(crate) fn lsp_stamp(&self, tool: &str, input: &Value, meta: &mut Value) {
        let Some(board) = &self.lsp else {
            return;
        };
        if !(tool.starts_with("lsp.") || tool.starts_with("code.")) {
            return;
        }
        if meta.is_null() {
            *meta = json!({});
        }
        if !meta.is_object() {
            return;
        }
        if let Some(s) = board.state_of(input, meta, &self.ctx) {
            meta["server_state"] = s;
        }
    }
}

/// The call's file: its `path`, else the first a rename wrote or a listing named.
fn file_of(input: &Value, meta: &Value, ctx: &ToolCtx) -> Option<PathBuf> {
    if let Some(p) = input.get("path").and_then(Value::as_str) {
        return Some(ctx.resolve(p));
    }
    ["wrote", "files"].iter().find_map(|k| {
        meta.get(*k)?
            .as_array()?
            .first()?
            .as_str()
            .map(PathBuf::from)
    })
}

/// The freshness of `path`'s diagnostics on `live`: what its result said (an edit's block), else
/// its last pushed list against its open version.
fn diagnostics_of(live: &Live, path: Option<&Path>, meta: &Value) -> &'static str {
    match meta.pointer("/lsp/freshness").and_then(Value::as_str) {
        Some("pulled" | "pushed") => return "fresh",
        Some("stale") => return "stale",
        Some("pending") => return "pending",
        Some("mixed") => return "mixed",
        _ => {}
    }
    let Some(path) = path else {
        return "none";
    };
    match (live.client.open_version(path), live.client.pushed(path)) {
        (_, None) => "none",
        (_, Some((None, _))) => "unversioned",
        (Some(v), Some((Some(p), _))) if p == v => "fresh",
        (_, Some((Some(_), _))) => "stale",
    }
}

impl Board {
    /// `meta.server_state` for a call on `input` whose result's meta is `meta`: none when no
    /// server serves its file.
    pub(crate) fn state_of(&self, input: &Value, meta: &Value, ctx: &ToolCtx) -> Option<Value> {
        let path = file_of(input, meta, ctx);
        let named = (
            meta.get("server").and_then(Value::as_str),
            meta.get("root").and_then(Value::as_str),
        );
        let (server, root) = match named {
            (Some(s), Some(r)) => (s.to_string(), PathBuf::from(r)),
            _ => {
                let (spec, root) = self.server_for(path.as_deref()?).ok()?;
                (spec.name, root)
            }
        };
        let live = lock(&self.up).get(&(server.clone(), root.clone())).cloned();
        let Some(live) = live else {
            return Some(
                json!({"server": server, "root": root, "name": null, "version": null,
                "index": "not started", "diagnostics": "none"}),
            );
        };
        let info = live.client.server_info();
        Some(json!({
            "server": server,
            "root": root,
            "name": info.as_ref().map(|i| i.name.clone()),
            "version": info.and_then(|i| i.version),
            "index": if live.is_ready() { "ready" } else { "loading" },
            "diagnostics": diagnostics_of(&live, path.as_deref(), meta),
        }))
    }
}
