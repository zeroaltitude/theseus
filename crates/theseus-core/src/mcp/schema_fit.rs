//! An MCP tool's input schema as the providers take it (issue 71).
//!
//! A server may put `oneOf`, `anyOf` or `allOf` at the root of a tool's
//! schema. Anthropic refuses a whole request that offers one ("input_schema
//! does not support oneOf, allOf, or anyOf at the top level"), so one such
//! tool failed every turn of every private place. Each MCP tool is offered
//! [`fit`]'s schema instead, the same to every provider:
//!
//! - a root that is not an object is `{"type": "object"}`, and one with no
//!   `type` gets `object`, as before;
//! - a root that declares `properties` keeps all of itself but those three
//!   keys;
//! - a root that declares none takes its fields from the branches it lost:
//!   their `properties` (a name whose schemas differ gets one `anyOf` of
//!   them, which providers take below the root), and as `required` the union
//!   of an `allOf`'s branches' and the intersection of a `oneOf`'s or an
//!   `anyOf`'s. Its own `additionalProperties` stays as it was;
//! - nothing below the root is touched.
//!
//! What was taken out is said at the end of the tool's description
//! ([`note`]), built once with the tool, so the model still reads the rules;
//! the server still checks them. The listing itself is never changed: the
//! cut of a tool that says a kept value (`offered.rs`) reads the server's
//! own, and so does the list's digest (`mod.rs`). A tool reaches
//! `McpTool::new`, and so this note, only once that cut has passed it; and
//! since words joined from a listing can make a value no part of it held,
//! what the tool would offer, this schema and the note included, is checked
//! again before it is (`McpBoard::may_offer_built`).

use std::sync::Arc;

use serde_json::{json, Map, Value};

use super::{McpBoard, McpTool};
use crate::scrub::Cuts;

/// The root keys a provider refuses, in the order they are said.
pub const ROOT_COMBINATORS: [&str; 3] = ["oneOf", "anyOf", "allOf"];

/// The most of a description's note, in characters, before its `…`: a
/// schema of any size adds no more than this to every request.
pub const NOTE_MAX: usize = 1_200;

/// The note's first words.
pub const NOTE_LEAD: &str =
    "Input rules the schema states beyond its fields (the server checks them):";

/// What a branch may hold and still be said as a form with no "(more
/// rules)": its fields, what it needs, and words. Its `additionalProperties`
/// goes unsaid: a form names the fields it is about.
const FORM_KEYS: [&str; 6] = [
    "type",
    "properties",
    "required",
    "additionalProperties",
    "title",
    "description",
];

/// What a field's schema may hold and still be read as a value it fixes.
const FIXED_KEYS: [&str; 5] = ["const", "enum", "type", "title", "description"];

/// A schema made fit to offer, and what its root lost.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub schema: Value,
    /// Each root key taken out, with what it held, in [`ROOT_COMBINATORS`]'
    /// order. Empty for a schema offered as it was listed.
    pub removed: Vec<(&'static str, Value)>,
}

impl Fit {
    /// The keys taken out, for the log.
    pub fn keys(&self) -> Vec<&'static str> {
        self.removed.iter().map(|(k, _)| *k).collect()
    }
}

/// `listed`, a server's schema for a tool, as it is offered.
pub fn fit(listed: &Value) -> Fit {
    let Some(root) = listed.as_object() else {
        return Fit {
            schema: json!({"type": "object"}),
            removed: Vec::new(),
        };
    };
    let mut kept = Map::new();
    let mut removed = Vec::new();
    for (k, v) in root {
        match ROOT_COMBINATORS.iter().find(|c| **c == k.as_str()) {
            Some(c) => removed.push((*c, v.clone())),
            None => {
                kept.insert(k.clone(), v.clone());
            }
        }
    }
    removed.sort_by_key(|(k, _)| ROOT_COMBINATORS.iter().position(|c| c == k));
    if !removed.is_empty() && !kept.get("properties").is_some_and(Value::is_object) {
        merge(&mut kept, &removed);
    }
    kept.entry("type").or_insert_with(|| json!("object"));
    Fit {
        schema: Value::Object(kept),
        removed,
    }
}

/// A root with no `properties` of its own takes its fields from the
/// branches it lost: each name's schema, or an `anyOf` of its distinct
/// schemas; and what the rules make every call need.
fn merge(root: &mut Map<String, Value>, removed: &[(&'static str, Value)]) {
    let mut fields: Vec<(String, Vec<Value>)> = Vec::new();
    let mut required = names(root.get("required"));
    let had = required.len();
    for (key, value) in removed {
        let branches = value.as_array().map(Vec::as_slice).unwrap_or_default();
        let props = branches
            .iter()
            .filter_map(|b| b.get("properties").and_then(Value::as_object));
        for (name, schema) in props.flatten() {
            match fields.iter_mut().find(|(n, _)| n == name) {
                Some((_, seen)) if seen.contains(schema) => {}
                Some((_, seen)) => seen.push(schema.clone()),
                None => fields.push((name.clone(), vec![schema.clone()])),
            }
        }
        let needs = match *key {
            "allOf" => union(branches),
            _ => intersection(branches),
        };
        for n in needs {
            push_new(&mut required, n);
        }
    }
    if !fields.is_empty() {
        let props = fields
            .into_iter()
            .map(|(name, mut seen)| match seen.len() {
                1 => (name, seen.remove(0)),
                _ => (name, json!({ "anyOf": seen })),
            })
            .collect();
        root.insert("properties".into(), Value::Object(props));
    }
    if required.len() > had {
        root.insert("required".into(), json!(required));
    }
}

/// The names a `required` lists; none for anything else.
fn names(v: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let listed = v.and_then(Value::as_array).into_iter().flatten();
    for n in listed.filter_map(Value::as_str) {
        push_new(&mut out, n.to_string());
    }
    out
}

fn push_new(list: &mut Vec<String>, name: String) {
    if !list.contains(&name) {
        list.push(name);
    }
}

/// What any branch requires, in the order first named.
fn union(branches: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for n in branches.iter().flat_map(|b| names(b.get("required"))) {
        push_new(&mut out, n);
    }
    out
}

/// What every branch requires; none when there is no branch, or one that is
/// not an object.
fn intersection(branches: &[Value]) -> Vec<String> {
    let Some((first, rest)) = branches.split_first() else {
        return Vec::new();
    };
    let mut out = names(first.get("required"));
    out.retain(|n| rest.iter().all(|b| names(b.get("required")).contains(n)));
    out
}

/// What `removed` said, for the end of the description: [`NOTE_LEAD`], then
/// one rule per key, cut at [`NOTE_MAX`] characters with `…`. `offered` is
/// [`fit`]'s schema, which a form's fields are read against.
pub fn note(removed: &[(&'static str, Value)], offered: &Value) -> String {
    note_with(&Cuts::live(), removed, offered)
}

/// [`note`], cut where `cuts` allows.
pub fn note_with(cuts: &Cuts, removed: &[(&'static str, Value)], offered: &Value) -> String {
    let fields = offered.get("properties").and_then(Value::as_object);
    let rules: Vec<String> = removed
        .iter()
        .map(|(key, value)| rule(key, value, fields))
        .collect();
    let text = format!("{NOTE_LEAD} {}", rules.join(" "));
    crate::scrub::safe::head_marked_with(cuts, &text, NOTE_MAX)
}

/// One removed key in words: a `oneOf` or an `anyOf` whose every branch
/// reads as a form, as its forms; anything else as its JSON.
fn rule(key: &str, value: &Value, fields: Option<&Map<String, Value>>) -> String {
    let lead = match key {
        "oneOf" => Some("exactly one of these forms"),
        "anyOf" => Some("at least one of these forms"),
        _ => None,
    };
    match lead.and_then(|l| forms(value, fields).map(|f| (l, f))) {
        Some((lead, said)) => {
            let listed: Vec<String> = said
                .iter()
                .enumerate()
                .map(|(i, f)| format!("({}) {f}", i + 1))
                .collect();
            format!("{lead}: {}.", listed.join("; "))
        }
        None => format!("{key}: {value}"),
    }
}

/// Each branch of `value` as a form; none when one is not an object or
/// fixes and needs nothing, so that the whole is said as its JSON.
fn forms(value: &Value, fields: Option<&Map<String, Value>>) -> Option<Vec<String>> {
    let branches = value.as_array().filter(|b| !b.is_empty())?;
    branches
        .iter()
        .map(|b| form(b.as_object()?, fields))
        .collect()
}

/// One branch: the values it fixes (`kind=draft`), the fields it needs
/// besides (`needs: a, b`), and "(more rules)" when it says anything else:
/// a key a form does not say, or a field whose schema is not the one offered.
fn form(branch: &Map<String, Value>, fields: Option<&Map<String, Value>>) -> Option<String> {
    let mut parts = Vec::new();
    let mut fixed = Vec::new();
    let mut more = branch.keys().any(|k| !FORM_KEYS.contains(&k.as_str()));
    let props = branch.get("properties").and_then(Value::as_object);
    for (name, schema) in props.into_iter().flatten() {
        match fixed_value(schema) {
            Some(v) => {
                parts.push(format!("{name}={v}"));
                fixed.push(name.as_str());
            }
            None => more |= fields.and_then(|f| f.get(name)) != Some(schema),
        }
    }
    let needs: Vec<String> = names(branch.get("required"))
        .into_iter()
        .filter(|n| !fixed.contains(&n.as_str()))
        .collect();
    if parts.is_empty() && needs.is_empty() {
        return None;
    }
    if !needs.is_empty() {
        parts.push(format!("needs: {}", needs.join(", ")));
    }
    let mut form = parts.join(", ");
    if more {
        form.push_str(" (more rules)");
    }
    Some(form)
}

/// The value a field's schema fixes: its `const`, or its `enum`'s values
/// joined by `|`, when it says nothing else but its type and words.
fn fixed_value(schema: &Value) -> Option<String> {
    let o = schema.as_object()?;
    if o.keys().any(|k| !FIXED_KEYS.contains(&k.as_str())) {
        return None;
    }
    if let Some(c) = o.get("const") {
        return Some(word(c));
    }
    let values = o.get("enum")?.as_array().filter(|v| !v.is_empty())?;
    Some(values.iter().map(word).collect::<Vec<_>>().join("|"))
}

/// A value as a form says it: a string bare, anything else as its JSON.
fn word(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

impl McpBoard {
    /// Say, once per tool and set of keys, each tool `rebuild` offers with
    /// its schema fit (the operator's trace in the daemon's log): its wire
    /// name and the root keys taken out.
    pub(super) fn say_fit(&self, tools: &[Arc<McpTool>]) {
        let mut said = self
            .fit_said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for t in tools.iter().filter(|t| !t.fit_keys.is_empty()) {
            let keys = t.fit_keys.join(", ");
            if said.insert(format!("{} {keys}", t.wire)) {
                tracing::info!(tool = %t.wire, removed = %keys,
                    "an MCP tool's schema has {keys} at its root, which a provider refuses: it is offered \
                     without, and its description says the rules (issue 71)");
            }
        }
    }
}

#[cfg(test)]
#[path = "tests_schema_fit.rs"]
mod tests;
