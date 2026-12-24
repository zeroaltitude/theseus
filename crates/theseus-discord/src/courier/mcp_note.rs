//! What the owner is told of an MCP server's tools, a prompt's definition, or a tool that is not offered.

use serde_json::Value;

/// What the owner is told when an MCP server's tools (`mcp_changed`) or a
/// prompt's definition (`mcp_prompt_changed`) changed, or a tool is not offered
/// (`mcp_changed` with `aside`, issue 71).
pub(crate) fn mcp_note(body: &Value) -> String {
    use theseus_core::owner_note::{detailed, note, Kind};
    let server = body["server"].as_str().unwrap_or("?");
    let summary = body["summary"].as_str().unwrap_or("");
    // A tool a provider refused, or whose listing the providers cannot take, set aside (issue 71): its name, not
    // the server's, is what the owner looks for.
    if let Some(tool) = body["aside"].as_str() {
        let said = note(
            Kind::Fyi,
            &format!("Theseus cannot use {tool} for now"),
            "It is a tool of a server you connected, described in a way the model's provider does not take.",
            "It is left out, and comes back by itself when the server describes it differently.",
        );
        return detailed(&said, &[summary, "`theseus mcp`"]);
    }
    match body["prompt"].as_str() {
        Some(prompt) => note(
            Kind::Fyi,
            &format!("{server} changed its prompt \u{201c}{prompt}\u{201d}"),
            &format!("It is not what it was when you last used it: {summary}."),
            "It was used as it is now.",
        ),
        None => note(
            Kind::Fyi,
            &format!("{server} offers other tools now"),
            &format!("What changed: {summary}."),
            "Theseus uses the new ones from its next message on.",
        ),
    }
}
