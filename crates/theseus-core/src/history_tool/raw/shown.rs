//! What a raw read shows of a node (issue 110): its texts, each named as a match names it.
//!
//! - A person's message: its text (or, for one written by reference, what its parts read now, an erased quote as
//!   erased), and each attachment's text.
//! - A reply: its text blocks. With `thinking` (and only where a call may be shown), the readable part of its
//!   reasoning: a `thinking` block's text. A `redacted_thinking` block, and a `thinking` block that carries only its
//!   provider's encrypted signature, hold nothing readable: they are counted, never searched.
//! - A tool call: its whole input, one `key: value` line per value, nested keys joined by dots, its strings as
//!   written (line breaks kept). Masked as the `ran` record masks a call (`ladder::ran`): every value the vault has
//!   given scrubbed first, on each whole value; a secret-named field's value hidden, and every value under it; an
//!   `argv` shown argument by argument (`ran::mask_argv_raw`); any other string's secret-shaped words masked, its
//!   blanks and paths kept as written (`ran::mask_spaced`); then the whole text scrubbed once more.
//! - A tool result: its content as stored (or what its parts read now), named with its tool and outcome
//!   (`ran::outcome`), and said to be cut when the store kept only its start.
//! - Any other node (a compaction's summary, a recall, a task's arrangement, a synthesis, a moved range, a
//!   tombstone, an imported message): nothing. Those are summaries, copies or no exchange's.

use serde_json::Value;

use crate::exchange::Exchange;
use crate::ladder::ran;
use crate::node::{AttachmentContent, Body, Node};
use crate::scrub::{Cuts, Scrubber};
use crate::store::Store;

/// What may be shown of a node's tool traffic and reasoning.
#[derive(Debug, Clone, Copy, Default)]
pub struct See {
    pub calls: bool,
    pub thinking: bool,
}

/// One text of a node: what it is, as a match names it; the text as stored (a call's input as its lines, unmasked:
/// what is matched first); a call's input, which is shown masked ([`Text::shown`]); and whether it shows another
/// person's words.
#[derive(Debug, Clone)]
pub struct Text {
    pub kind: String,
    pub text: String,
    pub input: Option<Value>,
    pub outside: bool,
}

impl Text {
    /// The text as a raw read shows it: a call's input masked ([`call_text`]), any other text scrubbed of the
    /// vault's values.
    pub fn shown(&self, scrubber: &Scrubber) -> String {
        match &self.input {
            Some(i) => call_text(i, scrubber),
            None => scrubber.scrub(&self.text).0,
        }
    }
}

/// A node's texts, and whether it holds reasoning stored unreadable.
#[derive(Debug, Default)]
pub struct Texts {
    pub texts: Vec<Text>,
    pub unreadable: bool,
}

/// What a person's message reads as: its text, or what its parts read now.
fn message_text(store: &Store, text: &str, parts: &[crate::quotes::Part]) -> String {
    match parts.is_empty() {
        true => text.to_string(),
        false => crate::quotes::render_with(parts, |q| crate::quotes::read(store, q)),
    }
}

/// Whether a reply's block holds reasoning that cannot be read: a redacted block, or a thinking block with no text
/// but its provider's signature.
fn unreadable(b: &Value) -> bool {
    let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default();
    match b.get("type").and_then(Value::as_str) {
        Some("redacted_thinking") => true,
        Some("thinking") => text("thinking").trim().is_empty() && !text("signature").is_empty(),
        _ => false,
    }
}

/// The texts node `n` of exchange `ex` shows, `see` saying what of its tool traffic and reasoning may be.
pub fn texts(store: &Store, n: &Node, ex: &Exchange, see: See, cuts: &Cuts) -> Texts {
    let mut out = Texts::default();
    let piece = |kind: String, text: String, outside: bool| Text {
        kind,
        text,
        input: None,
        outside,
    };
    let another = super::another(ex);
    match &n.body {
        // A pattern (`..`), reading a message's parts, never writing them.
        Body::UserMessage {
            text,
            attachments,
            parts,
            ..
        } => {
            let who = super::super::page::who(ex.person.as_deref(), cuts);
            out.texts.push(piece(
                format!("{who}, message"),
                message_text(store, text, parts),
                another,
            ));
            for a in attachments {
                if let AttachmentContent::Text { text, .. } = &a.content {
                    let name = super::super::page::cut(&a.name, 80, cuts);
                    out.texts.push(piece(
                        format!("{who}, attachment {name}"),
                        text.clone(),
                        another,
                    ));
                }
            }
        }
        Body::AssistantMessage { blocks, .. } => {
            out.texts.push(piece(
                "your reply".into(),
                crate::provider::text_of(blocks),
                another,
            ));
            out.unreadable = blocks.iter().any(unreadable);
            if see.thinking {
                out.texts.push(piece(
                    "your thinking".into(),
                    crate::provider::thinking_of(blocks),
                    another,
                ));
            }
        }
        Body::ToolCall { tool, input, .. } if see.calls => {
            let mut lines = Vec::new();
            lines_of(("", false), input, None, &mut lines);
            out.texts.push(Text {
                kind: format!("call {tool}"),
                text: lines.join("\n"),
                input: Some(input.clone()),
                outside: false,
            });
        }
        Body::ToolResult {
            tool,
            content,
            parts,
            truncated,
            external,
            ..
        } if see.calls => {
            let outcome = ran::outcome(&n.body).unwrap_or_default();
            let cut = if *truncated { ", stored cut" } else { "" };
            out.texts.push(piece(
                format!("result {tool}: {outcome}{cut}"),
                message_text(store, content, parts),
                another || external.is_some(),
            ));
        }
        _ => {}
    }
    out.texts.retain(|p| !p.text.trim().is_empty());
    out
}

/// A call's input as a raw read shows it, masked ([module docs](self)).
pub fn call_text(input: &Value, scrubber: &Scrubber) -> String {
    let mut lines = Vec::new();
    lines_of(("", false), input, Some(scrubber), &mut lines);
    scrubber.scrub(&lines.join("\n")).0
}

/// `v` under `key`, as lines: masked with `scrubber`, or as written with none. `hidden`: a secret-named field holds it
/// (its own name, or any name above it), so with a scrubber every value under it is shown as `[secret]`.
fn lines_of(
    (key, hidden): (&str, bool),
    v: &Value,
    scrubber: Option<&Scrubber>,
    out: &mut Vec<String>,
) {
    let join = |k: &str| match key.is_empty() {
        true => k.to_string(),
        false => format!("{key}.{k}"),
    };
    // The name a value is held under: its key's last part that is not a list's index.
    let name = key
        .rsplit('.')
        .find(|p| !p.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or_default();
    let hidden = hidden || (!name.is_empty() && ran::secret_name(name));
    let secret = scrubber.is_some() && hidden;
    match v {
        Value::Object(m) => m
            .iter()
            .for_each(|(k, v)| lines_of((&join(k), hidden), v, scrubber, out)),
        Value::Array(a) if !secret && name == "argv" && a.iter().all(Value::is_string) => {
            let argv: Vec<String> = a
                .iter()
                .map(|x| x.as_str().unwrap_or_default().to_string())
                .collect();
            let shown = match scrubber {
                Some(s) => ran::mask_argv_raw(&argv, s),
                None => argv,
            };
            out.push(format!("{key}: {}", shown.join(" ")));
        }
        Value::Array(a) => a
            .iter()
            .enumerate()
            .for_each(|(i, v)| lines_of((&join(&i.to_string()), hidden), v, scrubber, out)),
        Value::Null => {}
        Value::String(s) if s.is_empty() => out.push(format!("{key}: ")),
        _ if secret => out.push(format!("{key}: {}", ran::SECRET)),
        Value::String(s) => out.push(format!(
            "{key}: {}",
            match scrubber {
                Some(sc) => ran::mask_spaced(&sc.scrub(s).0),
                None => s.clone(),
            }
        )),
        other => out.push(format!("{key}: {other}")),
    }
}
