//! What the owner is told of an MCP server's tools, a prompt's definition, or a tool that is not offered.

use serde_json::Value;

/// What the owner is told when an MCP server's tools (`mcp_changed`) or a
/// prompt's definition (`mcp_prompt_changed`) changed, or a tool is not offered
/// (`mcp_changed` with `aside`, issue 71).
pub(crate) fn mcp_note(body: &Value) -> String {
    use theseus_core::owner_note::{note, Kind};
    let server = body["server"].as_str().unwrap_or("?");
    let summary = body["summary"].as_str().unwrap_or("");
    // A tool a provider refused, or whose listing the providers cannot take, set aside (issue 71): its name, not
    // the server's, is what the owner looks for.
    if let Some(tool) = body["aside"].as_str() {
        return note(
            Kind::Fyi,
            &format!("MCP tool {tool} is not offered"),
            summary,
            "`theseus mcp` lists what is set aside. A changed listing from the server offers it again.",
        );
    }
    match body["prompt"].as_str() {
        Some(prompt) => note(
            Kind::Fyi,
            &format!("MCP server {server}'s prompt {prompt} changed"),
            &format!("it changed since you last used it ({summary})"),
            "This use went ahead.",
        ),
        None => note(
            Kind::Fyi,
            &format!("MCP server {server} changed its tools"),
            &format!("the server sent a new list ({summary})"),
            "The new list is offered from the next turn.",
        ),
    }
}
