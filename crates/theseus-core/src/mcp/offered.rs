//! What a server that signs in may offer (issue 55): a tool whose public
//! metadata holds a value Theseus keeps is not offered at all. Its name, its
//! canonical and wire names, its description, its schema, and everything
//! else it says of itself (title, annotations, `_meta`: every key and every
//! value) are read by the daemon's scrubber; if the scrubber would change
//! any of them, the tool is dropped before the list is stored, published,
//! listed or sent. It is not masked and kept: a masked name cannot be
//! called, and a masked schema is not the server's. The owner is told a
//! count and the server's name, in fixed words, once per change of the
//! dropped set (its sorted names, hashed, never said), the tools dropped at
//! the last wire-name check counted with the rest. What the catalog would
//! offer of a tool that passed is checked too, as it is built: its schema as
//! fit and its description with the note of what the fit took out (issue
//! 71), since words joined from a listing can make a value no part of it
//! held (a field's name, `=`, an empty fixed value). A server with no
//! sign-in offers its list as it came.

use std::collections::BTreeSet;

use serde_json::Value;
use sha2::{Digest, Sha256};
use theseus_mcp::names;

use super::{Listed, McpBoard, McpTool, Server};
use crate::fact::mcp::McpToolsWithheld;
use crate::scrub::Scrubber;

/// The fixed words for `count` tools of `server` that are not offered.
pub fn withheld_words(server: &str, count: usize) -> String {
    match count {
        1 => format!(
            "1 tool of {server} is not offered: what it says of itself holds a value Theseus \
             keeps secret"
        ),
        n => format!(
            "{n} tools of {server} are not offered: what they say of themselves holds a value \
             Theseus keeps secret"
        ),
    }
}

/// Whether anything `t` says of itself, or a name it would be offered
/// under, holds a value the scrubber knows.
pub(super) fn says_a_kept_value(scrubber: &Scrubber, server: &str, t: &Listed) -> bool {
    tool_texts(server, t)
        .iter()
        .any(|text| scrubber.scrub(text).1 > 0)
}

/// Everything `t` of `server` says of itself, and the names it would be
/// offered under, as text: what is checked for a kept value here, and what
/// a new value is checked against at a sign-in's doors (`doors.rs`).
pub(super) fn tool_texts(server: &str, t: &Listed) -> Vec<String> {
    let whole = serde_json::to_value(t).unwrap_or(Value::Null);
    let mut texts = vec![
        names::canonical(server, &t.name),
        names::wire_name(server, &t.name),
        whole.to_string(),
    ];
    strings_of(&whole, &mut texts);
    texts
}

/// The identity of a dropped set: its sorted names, hashed. Empty for none.
fn identity(names: &BTreeSet<String>) -> String {
    if names.is_empty() {
        return String::new();
    }
    let mut h = Sha256::new();
    for n in names {
        h.update(n.as_bytes());
        h.update(b"\n");
    }
    hex::encode(&h.finalize()[..8])
}

/// Every key and every scalar of `v`, as text: a value is found whether
/// the server put it in a key, a string, or a number.
pub(super) fn strings_of(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Number(n) => out.push(n.to_string()),
        Value::Array(a) => a.iter().for_each(|x| strings_of(x, out)),
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                strings_of(x, out);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}

impl McpBoard {
    /// The tools of `tools` that `s` may offer: all of them for a server
    /// with no sign-in; for one that signs in, those that say no kept
    /// value. The names dropped are kept (`Live::dropped`) for `rebuild`,
    /// which says the count.
    pub(super) fn offered(&self, s: &Server, tools: Vec<Listed>) -> Vec<Listed> {
        if s.cfg.oauth.is_none() {
            return tools;
        }
        let scrubber = Scrubber::from_board(self.secrets.clone());
        let (dropped, kept): (Vec<Listed>, Vec<Listed>) = tools
            .into_iter()
            .partition(|t| says_a_kept_value(&scrubber, &s.name, t));
        s.live().dropped = dropped.into_iter().map(|t| t.name).collect();
        kept
    }

    /// Say `s`'s dropped set once per change: those `offered` dropped and
    /// those the last wire-name check did (`at_wire`), as one set. A change
    /// to an empty set says nothing.
    pub(super) fn tell_withheld(&self, s: &Server, at_wire: &BTreeSet<String>) {
        if s.cfg.oauth.is_none() {
            return;
        }
        let all: BTreeSet<String> = {
            let l = s.live();
            l.dropped.union(at_wire).cloned().collect()
        };
        let now = identity(&all);
        let was = std::mem::replace(&mut s.live().withheld, now.clone());
        if now == was || all.is_empty() {
            return;
        }
        let words = withheld_words(&s.name, all.len());
        tracing::warn!(server = %s.name, count = all.len(), "{words}");
        self.notice(serde_json::json!({"kind": "mcp_changed", "server": s.name,
            "summary": words}));
        self.record(McpToolsWithheld {
            server: s.name.clone(),
            count: all.len() as u64,
        });
    }

    /// Whether the catalog may offer `t` of `s` under `wire`: the last
    /// check, where a wire name made unique is known.
    pub(super) fn may_offer(&self, s: &Server, t: &Listed, wire: &str) -> bool {
        if s.cfg.oauth.is_none() {
            return true;
        }
        let scrubber = Scrubber::from_board(self.secrets.clone());
        !says_a_kept_value(&scrubber, &s.name, t) && scrubber.scrub(wire).1 == 0
    }

    /// Whether what the catalog would offer of `t`, a tool built from a
    /// listing [`Self::may_offer`] passed, says no kept value: its schema as
    /// fit and its description with the note (issue 71), read as the
    /// listing is, whole and by every key and scalar.
    pub(super) fn may_offer_built(&self, s: &Server, t: &McpTool) -> bool {
        if s.cfg.oauth.is_none() {
            return true;
        }
        let scrubber = Scrubber::from_board(self.secrets.clone());
        let schema = theseus_tools::Tool::input_schema(t);
        let mut texts = vec![t.description.clone(), schema.to_string()];
        strings_of(&schema, &mut texts);
        !texts.iter().any(|text| scrubber.scrub(text).1 > 0)
    }
}
