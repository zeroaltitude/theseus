//! What the owner's marks close (build 304). A soft signal made from a judge's notice (`act_label`, and the pair that
//! rests on it) says that Theseus doubted a call and told the owner. When he marks that notice `wrong` or `noise`, the
//! doubt is answered: its row raises nothing more, so the signal closes, and a pair that rested on it with it.
//!
//! Only this: the owner's own mark (`judge.label`, source `operator`, no agent's process behind it) on the whole
//! judgment, and only the notice made for that judgment's labels. No other row is ever left out, so no hard signal can
//! be closed here, and the displayed level still improves by his acknowledgement and by the clock alone (`floor.rs`).
//! What a row raises is `signals.rs`'s to say, and nothing of that changes.

use std::collections::HashSet;

use serde_json::Value;

use super::signals::Row;

/// The kind of the row his mark is.
pub const ROW: &str = "judge.label";

/// The judgments whose notices `rows` mark `wrong` or `noise`.
pub fn dismissed(rows: &[Row]) -> HashSet<String> {
    let text = |r: &Row, k: &str| r.data.get(k).and_then(Value::as_str).map(str::to_string);
    rows.iter()
        .filter(|r| r.kind == ROW)
        .filter(|r| text(r, "source").as_deref() == Some("operator"))
        .filter(|r| !text(r, "who").unwrap_or_default().contains("agent:"))
        .filter(|r| r.data.get("question").is_none_or(Value::is_null))
        .filter(|r| matches!(text(r, "label").as_deref(), Some("wrong" | "noise")))
        .filter_map(|r| text(r, "judgment"))
        .collect()
}

/// Whether `r` is the notice for the labels of a judgment in `dismissed`.
pub fn rests_on(r: &Row, dismissed: &HashSet<String>) -> bool {
    r.kind == "tool.notified"
        && r.data.get("by").and_then(Value::as_str) == Some("judge")
        && r.data.get("for_labels") == Some(&Value::Bool(true))
        && (r.data.get("judgment").and_then(Value::as_str)).is_some_and(|j| dismissed.contains(j))
}
