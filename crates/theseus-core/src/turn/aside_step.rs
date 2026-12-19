//! A provider's 400 that names an MCP tool (issue 71, line 2). The provider refuses the whole request for one tool's
//! schema and names the tool by its place in the request (`tools.17.custom.input_schema: ...`), so every later turn
//! that offered the tool failed the same way. Now the tool the 400 names is set aside (`mcp/aside.rs`): the catalog
//! stops offering it to every session, the owner is told once, and this turn's request spec leaves it out and the
//! call is made again at once, as for an image the provider refused (`model_call::hide_refused`).
//!
//! Only an MCP tool, and only a 400 about the tool's own definition, is read this way: any other 400, and a turn
//! that has set aside [`aside::PER_TURN`] tools already, fails as it did.

use super::*;
use crate::mcp::aside::{self, Refusal};

impl TurnRunner {
    /// Whether the loop asks again without the MCP tools `failure`, a provider's 400, names: they are set aside
    /// (`set` counts this turn's), left out of the spec, and said (a row each, the log, and the owner once when a
    /// tool is newly set aside).
    pub(super) fn tool_set_aside(
        &self,
        t: &mut Turn<'_>,
        spec: &mut RequestSpec,
        compiled: &Compiled,
        failure: &Failure,
        set: &mut usize,
    ) -> bool {
        let Some(ProviderError::InvalidRequest {
            status: 400,
            message,
        }) = failure.source.downcast_ref::<ProviderError>()
        else {
            return false;
        };
        if *set >= aside::PER_TURN {
            return false;
        }
        let at_ms = theseus_protocol::now_unix_ms();
        let mut left_out: Vec<String> = Vec::new();
        for named in aside::named(message) {
            // What the request sent for the tool: the 400 is about that definition.
            let Some(sent) = compiled.request.tools.get(named.index) else {
                continue;
            };
            let Some(wire) = sent["name"].as_str() else {
                continue;
            };
            // A tool listed in brief was sent cut (issue 135): the refusal is of its whole definition.
            let whole = self.tools.whole_of_brief(sent);
            match self
                .tools
                .mcp
                .refuse(whole.as_ref().unwrap_or(sent), &named.words, at_ms)
            {
                Refusal::New(a) => {
                    self.told_aside(t, &a);
                    left_out.push(wire.to_string());
                }
                Refusal::Held => left_out.push(wire.to_string()),
                Refusal::Other => {}
            }
        }
        if left_out.is_empty() {
            return false;
        }
        *set += left_out.len();
        spec.tools = spec.tools.without(&left_out);
        t.record(&fact::turn::LoopCut {
            decision: "tool_set_aside",
        });
        true
    }

    /// A tool newly set aside, said where it is looked for: a row (and its narrative line), the daemon's log, and
    /// the owner, once (an `mcp_changed` notice, which the binding words as a tool set aside).
    fn told_aside(&self, t: &mut Turn<'_>, a: &aside::Aside) {
        tracing::warn!(server = %a.server, tool = %a.wire, why = %a.why,
            "an MCP tool is set aside: a provider refused its definition, and the turn goes on without it (issue 71)");
        t.record(&a.fact());
        if let Err(e) = self.outbox.to_operator(None, a.notice()) {
            tracing::warn!(error = %format!("{e:#}"), "the notice of an MCP tool set aside was not written");
        }
    }
}
