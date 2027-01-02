//! `tools_describe` (issue 135): the full description and parameter text of one tool, or of every
//! tool of a group, by name. It is how a model reads what a tool listed in brief (`terse.rs`) left
//! out, and it answers for any tool. One tool for every group, not one per group: 45 of them would
//! cost about 4,500 tokens of definitions, and `aws_describe` is already a real AWS tool.
//!
//! It reads the place's own catalog before any cut, so it never shows a tool the place may not
//! use (the place rule, the place's ceiling and policy decide that catalog, as they decide the
//! request's tools). The runtime runs it (`ToolRuntime::describe`), as it runs `tools_find`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{json, Value};
use theseus_protocol::Plan;
use theseus_tools::{Backend, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput};

use super::family;

/// The tool's name, and its wire name.
pub const DESCRIBE: &str = "tools.describe";
pub const WIRE: &str = "tools_describe";
/// The result's meta: whether a tool server wrote some of its words (a description, a parameter's). They are asked
/// about as outside text is (`content::own_words`), whatever else stands beside them.
pub const SERVED: &str = "served";

/// How deep what is inside a parameter is listed.
const DEPTH: usize = 6;

pub struct DescribeTool;

impl Tool for DescribeTool {
    fn name(&self) -> &'static str {
        DESCRIBE
    }
    fn description(&self) -> &'static str {
        "The full description and parameters of one tool, or of every tool in a group, by name (\"fs_read\", \"files\")."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"name": {"type": "string"}},
            "required": ["name"],
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        Backend::Async
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan {
            summary: format!("describe tools: {}", name_of(input)?),
            ..Default::default()
        })
    }
    fn run_async(&self, _input: &Value, _ctx: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "tools.describe runs through the runtime, which knows the place's tools",
        ))))
    }
}

fn name_of(input: &Value) -> Result<String, String> {
    input
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| crate::scrub::safe::head(n, 200).0.to_string())
        .ok_or_else(|| "give a name: a tool's (fs_read) or a group's (files)".to_string())
}

/// The answer to a `tools_describe` over `catalog`, the place's full definitions; `wire_of` gives a tool name's
/// wire name where the catalog knows it (an MCP tool's, whose wire name is not its name with its dots replaced).
pub fn run(
    input: &Value,
    catalog: &[Value],
    wire_of: impl Fn(&str) -> Option<String>,
) -> Result<ToolOutput, ToolFailure> {
    let name = name_of(input).map_err(ToolFailure::new)?;
    if crate::chat_acts::conditional(&name) || crate::chat_acts::is_chat_act_wire(&name) {
        return Ok(ToolOutput {
            text: format!(
                "{name} is offered only where it applies, and then in full: its description in your tools is the whole of it."
            ),
            meta: json!({ SERVED: false }),
        });
    }
    let wire = wire_of(&name);
    let (text, served) = described(wire.as_deref().unwrap_or(&name), catalog);
    Ok(ToolOutput {
        text,
        meta: json!({ SERVED: served }),
    })
}

/// Whether a definition's words are a tool server's own.
fn is_served(d: &Value) -> bool {
    (d["name"].as_str()).is_some_and(|w| w.starts_with("mcp__"))
}

/// The text for `name`: a group's tools, one tool, or, for a name that is neither, the groups; and whether a tool
/// server wrote some of it.
fn described(name: &str, catalog: &[Value]) -> (String, bool) {
    let wire_of = |d: &Value| d["name"].as_str().unwrap_or_default().to_string();
    let mut groups: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for d in catalog {
        let wire = wire_of(d);
        if wire.is_empty() {
            continue;
        }
        groups.entry(family::of_wire(&wire)).or_default().push(d);
    }
    let want = name.trim().to_lowercase();
    if let Some(tools) = groups.get(&want) {
        let mut out = format!(
            "{want}: {} ({} tool{})\n",
            family::holds(
                &want,
                tools
                    .iter()
                    .map(|d| wire_of(d))
                    .collect::<Vec<_>>()
                    .iter()
                    .map(String::as_str)
            ),
            tools.len(),
            if tools.len() == 1 { "" } else { "s" }
        );
        for d in tools {
            out.push('\n');
            out.push_str(&tool_text(d));
        }
        return (out, tools.iter().any(|d| is_served(d)));
    }
    let as_wire = wire_form(&want);
    if let Some(d) = catalog
        .iter()
        .find(|d| wire_of(d).to_lowercase() == as_wire)
    {
        return (tool_text(d), is_served(d));
    }
    let list: Vec<String> = groups
        .iter()
        .map(|(g, t)| format!("{g} ({})", t.len()))
        .collect();
    let text = format!(
        "No tool or group here is named {name:?}. Give a tool's name (as you call it) or one of the groups: {}.",
        list.join(", ")
    );
    (text, false)
}

#[cfg(test)]
fn answer(name: &str, catalog: &[Value]) -> String {
    described(name, catalog).0
}

/// A name as its wire name: `aws.s3.list` is `aws_s3_list`, `mcp:docs/search` is
/// `mcp__docs__search`; a wire name is itself.
fn wire_form(name: &str) -> String {
    match name.strip_prefix("mcp:").and_then(|r| r.split_once('/')) {
        Some((server, tool)) => format!("mcp__{server}__{tool}"),
        None => theseus_tools::wire_name(name),
    }
}

/// One tool: its name, its whole description, and each parameter with its type, whether it is
/// required, its choices and its own description; what is inside a parameter (an object's fields, an
/// array's items, each choice of a `oneOf`/`anyOf`, an object's other keys) under it, with its own
/// descriptions, to [`DEPTH`] levels. Nothing a schema says in prose is left out above that depth.
pub fn tool_text(d: &Value) -> String {
    let mut out = format!(
        "## {}\n{}\n",
        d["name"].as_str().unwrap_or_default(),
        d["description"].as_str().unwrap_or_default().trim()
    );
    let schema = &d["input_schema"];
    let mut body = String::new();
    inner(&mut body, schema, 0);
    match body.is_empty() {
        true => out.push_str("Parameters: none.\n"),
        false => {
            out.push_str("Parameters:\n");
            out.push_str(&body);
        }
    }
    out
}

/// One line: `- label (kind[, required]): description`.
fn line(out: &mut String, depth: usize, label: &str, p: &Value, required: bool) {
    let mut kind = kind_of(p);
    if required {
        kind.push_str(", required");
    }
    let _ = write!(out, "{}- {label} ({kind})", "  ".repeat(depth));
    match p["description"].as_str().map(str::trim) {
        Some(text) if !text.is_empty() => {
            let _ = writeln!(out, ": {text}");
        }
        _ => out.push('\n'),
    }
}

/// What is inside `schema`, one level down from `depth`.
fn inner(out: &mut String, schema: &Value, depth: usize) {
    if depth >= DEPTH {
        return;
    }
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if let Some(props) = schema["properties"].as_object() {
        for (name, p) in props {
            line(out, depth, name, p, required.contains(&name.as_str()));
            inner(out, p, depth + 1);
        }
    }
    let items = &schema["items"];
    if items.is_object() && (has_prose(items) || items["properties"].is_object()) {
        line(out, depth, "each item", items, false);
        inner(out, items, depth + 1);
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        for (i, b) in schema[key].as_array().into_iter().flatten().enumerate() {
            if has_prose(b) || b["properties"].is_object() {
                line(
                    out,
                    depth,
                    &format!("{} {}", choice_word(key), i + 1),
                    b,
                    false,
                );
                inner(out, b, depth + 1);
            }
        }
    }
    let other = &schema["additionalProperties"];
    if other.is_object() && (has_prose(other) || other["properties"].is_object()) {
        line(out, depth, "any other key", other, false);
        inner(out, other, depth + 1);
    }
}

fn choice_word(key: &str) -> &'static str {
    match key {
        "allOf" => "also",
        _ => "or",
    }
}

/// Whether a schema, or anything inside it, has a description.
fn has_prose(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, v)| k == "description" || has_prose(v)),
        Value::Array(a) => a.iter().any(has_prose),
        _ => false,
    }
}

/// A parameter's type in words: `string`, `array of string`, `one of "a", "b"`, `integer or null`.
fn kind_of(p: &Value) -> String {
    if let Some(e) = p["enum"].as_array() {
        let vals: Vec<String> = e.iter().map(Value::to_string).collect();
        return format!("one of {}", vals.join(", "));
    }
    if let Some(c) = p.get("const") {
        return format!("always {c}");
    }
    let one = |t: &Value| match t {
        Value::String(s) if s == "array" => match kind_of(&p["items"]).as_str() {
            "any" => "array".to_string(),
            k => format!("array of {k}"),
        },
        Value::String(s) => s.clone(),
        _ => "any".to_string(),
    };
    match &p["type"] {
        Value::Array(ts) => ts.iter().map(one).collect::<Vec<_>>().join(" or "),
        t @ Value::String(_) => one(t),
        _ => {
            let alts = ["anyOf", "oneOf"]
                .iter()
                .find_map(|k| p[*k].as_array())
                .map(|a| a.iter().map(kind_of).collect::<Vec<_>>().join(" or "));
            alts.unwrap_or_else(|| "any".to_string())
        }
    }
}

#[cfg(test)]
#[path = "tests_describe.rs"]
mod tests;
