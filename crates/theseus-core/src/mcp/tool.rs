//! `McpTool` (M7 §2.1, step 36b): one tool an MCP server lists, behind the
//! one `Tool` contract, as an async call (it waits on another process, as
//! `http.fetch` waits on the network).
//!
//! - Its canonical name is `mcp:<server>/<tool>`, which the gate resolves
//!   (`[policy.mcp]`); the model calls it by its wire name,
//!   `mcp__<server>__<tool>` (`theseus_mcp::names`).
//! - It is `Run` and `NonRepeatable` unless the operator lists it in the
//!   server's `read`, which makes it `Read` and `SafeToRepeat`. The server's
//!   own hints are shown on every surface and loosen nothing: the server is
//!   untrusted, and `Read` would let a call past the gate unasked.
//! - Its result is outside text unless the server is `external = false`:
//!   a session that reads one holds (T1). So is an error result, which is
//!   the server's text too.
//! - A call to a server that is not up waits for that server alone, then
//!   fails `mcp_unavailable`; a call whose connection ended or timed out is
//!   `outcome_unknown`, and nothing runs it again.
//! - Its schema is the listing's as a provider takes it (`schema_fit`,
//!   issue 71): no `oneOf`, `anyOf` or `allOf` at its root, and what they
//!   said at the end of its description. Both are made once, here.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_mcp::types::Tool as Listed;
use theseus_tools::{
    AsyncRun, Backend, External, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::Server;

/// The most of a tool's description the model reads: the server's text is
/// in every turn's definitions.
pub const DESCRIPTION_MAX: usize = 2_000;

/// Every string an MCP call's arguments hold, at any depth, for the gate to
/// read the paths they name (`plan`). An object's keys are the server's
/// schema, not its data, so only values are read.
pub(crate) fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(o) => o.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// A description cut to [`DESCRIPTION_MAX`] characters, saying so.
pub fn cap_description(d: &mut String) {
    if let (kept, true) = crate::scrub::safe::head(d, DESCRIPTION_MAX) {
        let at = kept.len();
        d.truncate(at);
        d.push_str(" …[cut at 2,000 characters]");
    }
}

pub struct McpTool {
    pub(super) server: Arc<Server>,
    pub listed: Listed,
    /// `mcp:<server>/<tool>`.
    pub canonical: String,
    /// `mcp__<server>__<tool>`, unique on the board.
    pub wire: String,
    pub description: String,
    /// The schema offered: the listing's, fit for every provider.
    schema: Value,
    /// The root keys `schema_fit` took out of the listing's schema: none for
    /// most tools.
    pub fit_keys: Vec<&'static str>,
    read: bool,
    /// The daemon's secrets: what a server that signs in answers is masked
    /// by them where the core takes it (issue 55).
    secrets: Arc<crate::secrets::SecretBoard>,
}

impl McpTool {
    pub(super) fn new(
        server: Arc<Server>,
        listed: Listed,
        wire: String,
        secrets: Arc<crate::secrets::SecretBoard>,
    ) -> Self {
        let canonical = theseus_mcp::names::canonical(&server.name, &listed.name);
        let mut description = listed
            .description
            .clone()
            .or_else(|| listed.title.clone())
            .unwrap_or_else(|| format!("{} (no description given)", listed.name));
        cap_description(&mut description);
        // The server's own description first, as it came; then the rules its
        // schema's root held, which a provider would refuse. `listed` passed
        // the cut of a tool that says a kept value before it got here, and
        // what is made here is checked again before it is offered
        // (`McpBoard::may_offer_built`).
        let fit = super::schema_fit::fit(&listed.input_schema);
        if !fit.removed.is_empty() {
            description.push_str("\n\n");
            description.push_str(&super::schema_fit::note(&fit.removed, &fit.schema));
        }
        let fit_keys = fit.keys();
        let read = server.cfg.read.contains(&listed.name);
        Self {
            server,
            listed,
            canonical,
            wire,
            description,
            schema: fit.schema,
            fit_keys,
            read,
            secrets,
        }
    }

    pub fn server(&self) -> &str {
        &self.server.name
    }

    /// `text` as a place that shows it may (issue 71): every value Theseus keeps is masked in it, whatever the
    /// server's sign-in. What says a tool is not offered (the provider's words, the check's reason, the tool's own
    /// name) may echo what a request held, or hold a value a server chose to put there.
    pub(super) fn masked(&self, text: &str) -> String {
        crate::scrub::Scrubber::from_board(self.secrets.clone())
            .scrub(text)
            .0
    }

    /// Whether anything its server said of this tool holds a value Theseus keeps, whatever the server's sign-in: its
    /// name, the canonical and wire names made of it, its description, and every key and value of its schema, each
    /// read as the server wrote it (`offered.rs`). A name is changed on its way to a wire name (`=` is no character of
    /// one) and a reason quotes a field's name one line and cut, so what is said of a tool made of such a value cannot
    /// be masked after the change: nothing derived from it is shown (`aside.rs`).
    pub(super) fn holds_a_kept_value(&self) -> bool {
        let scrubber = crate::scrub::Scrubber::from_board(self.secrets.clone());
        // One scan of everything the server said, the texts joined by a character no value holds: a value is whole in
        // one of them or in none, and a server that lists thousands of such tools costs one pass each.
        let said = super::offered::tool_texts(&self.server.name, &self.listed).join("\u{0}");
        scrubber.scrub(&said).1 > 0
    }

    /// The schema this tool is offered with, as `Tool::input_schema` gives it, without a copy.
    pub(super) fn fit_schema(&self) -> &Value {
        &self.schema
    }

    /// Whether the definition a request sent for this tool (its `tools[n]`) is the one the tool is offered with now.
    /// A provider's 400 is about what was sent: a server that listed the tool differently since has a tool that
    /// 400 says nothing of.
    pub(super) fn offers_as(&self, sent: &Value) -> bool {
        use crate::tools_defer::terse;
        let line = sent["description"].as_str();
        sent["name"].as_str() == Some(self.wire.as_str())
            && ((line == Some(self.description.as_str()) && sent["input_schema"] == self.schema)
                // Listed in brief (issue 135): its line cut and its schema bared, which is what a 400 is about.
                || (line.is_some_and(|l| terse::words(l) <= terse::MAX_WORDS)
                    && sent["input_schema"] == terse::bare(&self.schema)))
    }

    /// The server's own hints, shown and never acted on.
    pub fn hints(&self) -> Vec<String> {
        let Some(a) = &self.listed.annotations else {
            return Vec::new();
        };
        [
            (a.read_only_hint, "read-only"),
            (a.destructive_hint, "destructive"),
            (a.idempotent_hint, "idempotent"),
            (a.open_world_hint, "open-world"),
        ]
        .iter()
        .filter_map(|(v, name)| {
            v.map(|b| match b {
                true => name.to_string(),
                false => format!("not {name}"),
            })
        })
        .collect()
    }

    fn start_wait(&self) -> Duration {
        Duration::from_secs(self.server.cfg.start_timeout_secs)
    }

    fn call_timeout(&self) -> Duration {
        Duration::from_secs(self.server.cfg.call_timeout_secs)
    }
}

impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.canonical
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn input_schema(&self) -> Value {
        // A provider wants an object's schema with no combinator at its
        // root: made once, when the tool was built (`schema_fit`).
        self.schema.clone()
    }

    fn class(&self) -> ToolClass {
        match self.read {
            true => ToolClass::Read,
            false => ToolClass::Run,
        }
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        match self.read {
            true => Retry::SafeToRepeat,
            false => Retry::NonRepeatable,
        }
    }

    fn family(&self) -> &str {
        "mcp"
    }

    fn wire_name(&self) -> String {
        self.wire.clone()
    }

    /// The wait for its server, then the call, within the in-process
    /// deadline's reach.
    fn deadline(&self) -> Option<Duration> {
        Some(self.start_wait() + self.call_timeout() + Duration::from_secs(5))
    }

    /// The gate decides by name, as it always does: the plan names the
    /// server and the tool, and reads no meaning into the arguments — except
    /// a string that is a path whole, which the floor holds when it is
    /// Theseus's own state or the vault's token (the floor reviewer's F1,
    /// 2026-11-10: an MCP call's plan carried no resource, no argv and no
    /// line, so there was nothing of it for the floor to read at all).
    ///
    /// Its arguments go in `lines` as the typed values they are: the floor
    /// judges each string whole, as it judges a file tool's path, and never
    /// reads one as a shell line (no security decision reads a command line;
    /// the owner, 2026-12-05).
    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        if !(input.is_object() || input.is_null()) {
            return Err(format!(
                "{}'s input must be an object, as its schema says",
                self.wire
            ));
        }
        let mut lines = vec![];
        strings(input, &mut lines);
        Ok(Plan {
            summary: format!("{} {}", self.canonical, super::short(input, 120)),
            lines,
            ..Plan::default()
        })
    }

    fn run_async(&self, input: &Value, _ctx: &ToolCtx) -> AsyncRun {
        let server = self.server.clone();
        let name = self.listed.name.clone();
        let canonical = self.canonical.clone();
        let args = input.clone();
        let (wait, timeout) = (self.start_wait(), self.call_timeout());
        // A server that signs in knows its token, and may write it in what it
        // answers: every value the daemon keeps is masked here, where the core
        // takes the answer, before it is a failure, an output, a fact or a
        // line of a log. A result's words stay the server's own otherwise.
        let mask = self
            .server
            .cfg
            .oauth
            .is_some()
            .then(|| crate::scrub::Scrubber::from_board(self.secrets.clone()));
        Box::pin(async move {
            let external = server.cfg.external.then(|| External {
                url: canonical.clone(),
            });
            let client = server.client(wait).await.map_err(|why| ToolFailure {
                message: format!(
                    "mcp_unavailable: {why}. Nothing was sent; it may be called again."
                ),
                meta: json!({"mcp_unavailable": true, "server": server.name}),
            })?;
            server
                .calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let opts = theseus_mcp::client::CallOptions {
                timeout: Some(timeout),
                ..Default::default()
            };
            let started = std::time::Instant::now();
            let r = client.call_tool_with(&name, args, &opts).await;
            let ms = started.elapsed().as_millis() as u64;
            match r {
                Ok(r) => {
                    let text = match &mask {
                        Some(m) => m.scrub(&r.text_for_model()).0,
                        None => r.text_for_model(),
                    };
                    let meta = json!({"server": server.name, "tool": name, "mcp_ms": ms,
                        "is_error": r.is_error});
                    if r.is_error {
                        server
                            .errors
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        // The server's own words, still outside text.
                        let mut meta = meta;
                        if let Some(e) = &external {
                            meta["external"] = json!(e.url);
                        }
                        return Err(ToolFailure {
                            message: format!("{canonical} answered an error: {text}"),
                            meta,
                        });
                    }
                    Ok((ToolOutput { text, meta }, external))
                }
                Err(e) => {
                    server
                        .errors
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let unknown = e.outcome_unknown();
                    let then = match (unknown, e) {
                        (true, e) => format!(
                            "{e}. Whether it ran at the server is unknown: check before calling it again."
                        ),
                        (false, e @ theseus_mcp::Error::Unreachable(_)) => {
                            format!("{e}. Nothing was sent.")
                        }
                        (false, e) => e.to_string(),
                    };
                    let mut meta = json!({"server": server.name, "tool": name, "mcp_ms": ms,
                        "outcome_unknown": unknown});
                    if let Some(source) = &external {
                        meta["external"] = json!(source.url);
                    }
                    Err(ToolFailure {
                        message: format!("{canonical}: {then}"),
                        meta,
                    })
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "tests_tool_cut.rs"]
mod tests_cut;
