//! What a tool call writes back (spec §3.16): a call's failure as its
//! result, the answer for a call that never ran, the `ResultNode` a call site
//! fills, the call input a toollet refused, and the reply's unanswered
//! calls. Split from `toolrun.rs`, which imports them so the call sites keep
//! their paths.

use std::collections::HashSet;

use serde_json::Value;
use theseus_kernel::Action;
use theseus_protocol::GateRecord;

use super::kept;
use crate::node::{Body, Node, ResultStatus};
use crate::provider::ToolUse;

/// An async call's failure, as its result: `unknown` when the tool says its
/// outcome is (a connection that ended while it waited), and outside text
/// when the tool says its words are (an MCP server's error result).
#[allow(clippy::type_complexity)]
pub(super) fn failure(
    message: String,
    meta: Value,
) -> (
    ResultStatus,
    String,
    Value,
    Option<theseus_tools::Media>,
    Option<theseus_tools::External>,
) {
    let status = match meta.get("outcome_unknown").and_then(Value::as_bool) {
        Some(true) => ResultStatus::Unknown,
        _ => ResultStatus::Error,
    };
    let external = meta
        .get("external")
        .and_then(Value::as_str)
        .map(|url| theseus_tools::External { url: url.into() });
    (status, message, meta, None, external)
}

/// A request's status and marker from its meta (`http.request`, issue 65): `outcome_unknown` is
/// unknown, `failed` (a 4xx or 5xx) is an error, and `external` is where its text came from. An
/// error before the request went out keeps its status, with no marker.
pub(super) fn sent(
    status: ResultStatus,
    meta: &Value,
) -> (ResultStatus, Option<theseus_tools::External>) {
    if status != ResultStatus::Ok {
        return (status, None);
    }
    let status = match (meta["outcome_unknown"].as_bool(), meta["failed"].as_bool()) {
        (Some(true), _) => ResultStatus::Unknown,
        (_, Some(true)) => ResultStatus::Error,
        _ => ResultStatus::Ok,
    };
    let external = meta["external"]
        .as_str()
        .map(|url| theseus_tools::External { url: url.into() });
    (status, external)
}

/// What a call that never ran tells the model: who declined it, that nobody
/// answered its question in time, or why it was cancelled (its action's
/// resolution).
pub(super) fn not_run_answer(a: &Action) -> (ResultStatus, String) {
    // An expired question is no one's decline (theseus-830).
    if let Some(answer) = crate::rpc::expired_answer(a) {
        return answer;
    }
    // A decline records who declined; the model reads only the note.
    match a.declined_note() {
        Some(note) => (
            ResultStatus::Declined,
            format!("Not run: the operator declined this call ({note})."),
        ),
        None => (
            ResultStatus::Cancelled,
            format!(
                "Not run: {}.",
                a.resolution.as_deref().unwrap_or("cancelled")
            ),
        ),
    }
}

/// A tool result to write: the call it answers, its status and text, and
/// what else the call site knows. Name only what differs from `new`, as
/// `ResultNode { late: true, ..ResultNode::new(…) }`.
pub(super) struct ResultNode<'a> {
    pub(super) tool_use_id: &'a str,
    pub(super) tool: &'a str,
    pub(super) status: ResultStatus,
    /// Before it is scrubbed and capped.
    pub(super) text: String,
    pub(super) correlation_id: Option<&'a str>,
    pub(super) duration_ms: Option<u64>,
    pub(super) late: bool,
    /// Bytes of the whole output; the text's own length when None.
    pub(super) bytes_total: Option<u64>,
    pub(super) meta: Value,
    pub(super) image: Option<crate::node::Attachment>,
    /// Where its text came from, when that is outside Theseus (DD5).
    pub(super) external: Option<theseus_tools::External>,
    /// The line its text ends with, past the cap: the native call a job of
    /// the daemon's own CLI stands in for (`native::hint`, theseus-8c8s).
    pub(super) hint: Option<String>,
    /// Where the output in its text is, kept whole when cut (theseus-v73m).
    pub(super) kept: Option<kept::Source>,
    /// Its text as parts, kept in place of its words (issue 49).
    pub(super) by_ref: Option<super::parts::ByRef<'a>>,
}

impl<'a> ResultNode<'a> {
    pub(super) fn new(
        tool_use_id: &'a str,
        tool: &'a str,
        status: ResultStatus,
        text: impl Into<String>,
    ) -> Self {
        Self {
            tool_use_id,
            tool,
            status,
            text: text.into(),
            correlation_id: None,
            duration_ms: None,
            late: false,
            bytes_total: None,
            meta: Value::Null,
            image: None,
            external: None,
            hint: None,
            kept: None,
            by_ref: None,
        }
    }

    /// `line` after its text and past its cap, named in the meta with any other such line, so `content::item_text`
    /// never reads it as the program's output.
    pub(super) fn say_after(&mut self, line: String) {
        let key = crate::call_groups::hint::META;
        let own = match self.meta.get(key).and_then(Value::as_str) {
            Some(before) => format!("{before}\n{line}"),
            None => line.clone(),
        };
        if !self.meta.is_object() {
            self.meta = serde_json::json!({});
        }
        self.meta[key] = Value::String(own);
        self.hint = Some(match self.hint.take() {
            Some(h) => format!("{h}\n{line}"),
            None => line,
        });
    }

    /// The diagnostics of an earlier edit that have come since (`lsp::edits`), after its text; `meta.lsp.arrived` says
    /// what they were, beside what this call's own edit says.
    fn say_late(&mut self, a: crate::lsp::Attached) {
        self.say_after(a.text.trim_start_matches('\n').to_string());
        if !self.meta["lsp"].is_object() {
            self.meta["lsp"] = serde_json::json!({});
        }
        self.meta["lsp"]["arrived"] = a.meta["arrived"].clone();
    }
}

impl super::ToolRuntime {
    /// `r` with an edit's errors that came late: they ride on the session's next result, whatever its tool (issue 143).
    pub(super) fn with_late<'a>(
        &self,
        tc: &super::TurnCtx<'_>,
        mut r: ResultNode<'a>,
    ) -> ResultNode<'a> {
        if let Some(a) = self.lsp_late(tc) {
            r.say_late(a);
        }
        r
    }
}

/// A call whose input the toollet refused, or that its place may not make
/// (`refused`, the place rule), or that `undo.v1` held before the order ran
/// (`held`, theseus-p5kln); its gate record is still stored.
pub(super) struct Invalid {
    pub(super) record: Box<GateRecord>,
    pub(super) error: String,
    pub(super) refused: bool,
    /// Boxed: `gate` returns this as its `Err`, and clippy's
    /// `result_large_err` holds that variant under 128 bytes
    /// (theseus-p5kln added the hold's summary, which crossed it).
    pub(super) held: Option<Box<super::reversible::Hold>>,
}

/// The last assistant message, and its `tool_use`s with no result yet.
pub(super) fn unanswered(nodes: &[(u64, crate::stub::Stub)]) -> Option<(&Node, Vec<ToolUse>)> {
    use crate::stub::Kind;
    let at = nodes
        .iter()
        .rposition(|(_, n)| n.kind == Kind::AssistantMessage)?;
    let last = &nodes[at].1;
    // A call's result follows the reply that holds it: only what came after
    // is read, so a long session's earlier results stay stubs (step 33).
    let answered: HashSet<&str> = nodes[at + 1..]
        .iter()
        .filter(|(_, n)| n.kind == Kind::ToolResult)
        .filter_map(|(_, n)| match &n.body {
            Body::ToolResult {
                tool_use_id,
                late: false,
                ..
            } => Some(tool_use_id.as_str()),
            _ => None,
        })
        .collect();
    let Body::AssistantMessage { blocks, .. } = &last.body else {
        return None;
    };
    let pending = crate::provider::tool_uses_in(blocks)
        .into_iter()
        .filter(|u| !answered.contains(u.id.as_str()))
        .collect();
    Some((&**last, pending))
}
