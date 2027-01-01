//! A scripted turn of several steps (theseus-7gir.13): a rule is matched on
//! the turn's opening user text, the last user message that carries a plain
//! text block (not a harness's `<system-reminder>`, nor the task graph's
//! view). Its step, when the text names a run's marker (`marker=<word>`), is
//! the requests the rule has answered for that marker (the stand-in counts
//! them): Claude Code merges its messages by role, so a turn's own results
//! can sit before its prompt in one message, and no reading of the messages
//! gives the step. Without a marker, it is how many user messages with tool
//! results came after the opening one. Reminders (`<system-reminder>`) never
//! open a turn.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Hold a step's answer until `gate` exists, saying so in `<gate>.up`. It also ends once the
/// gate's directory is gone (the test ended), or in 300 s (a test killed outright leaves it).
pub fn hold_at(gate: &Path) {
    let mut up = gate.as_os_str().to_owned();
    up.push(".up");
    let _ = std::fs::write(up, "");
    let t0 = Instant::now();
    while !gate.exists()
        && gate.parent().is_some_and(Path::is_dir)
        && t0.elapsed() < Duration::from_secs(300)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A text block a harness adds, not the person's words.
fn harness_text(t: &str) -> bool {
    t.trim_start().starts_with("<system-reminder>") || theseus_core::task_graph::view::is_head(t)
}

/// A message's plain text: a string, or its last text block but the
/// harness's (Claude Code merges a turn's prompt into the message that holds
/// the turns before it, so the last is this turn's).
fn plain(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .rfind(|t| !harness_text(t))
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

/// The turn's opening user text, and its step: the user messages with tool
/// results after the opening message, and the opening message itself when a
/// result follows its text there (Claude Code merges a result into the
/// message that holds the prompt, after it).
pub fn opening_text(req: &Value) -> (String, usize) {
    let Some(msgs) = req["messages"].as_array() else {
        return (String::new(), 0);
    };
    let is_result = |b: &Value| b["type"] == "tool_result";
    let has_result = |m: &Value| {
        m["content"]
            .as_array()
            .is_some_and(|c| c.iter().any(is_result))
    };
    let Some(at) = msgs
        .iter()
        .rposition(|m| m["role"] == "user" && !plain(m).trim().is_empty())
    else {
        return (String::new(), 0);
    };
    let later = msgs[at + 1..]
        .iter()
        .filter(|m| m["role"] == "user" && has_result(m))
        .count();
    let blocks = msgs[at]["content"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let last_text = blocks
        .iter()
        .rposition(|b| b["text"].as_str().is_some_and(|t| !harness_text(t)));
    let within = last_text.is_some_and(|i| blocks[i + 1..].iter().any(is_result));
    (plain(&msgs[at]), later + usize::from(within))
}

/// The word after `marker=` in `text`, the run's unique marker; empty when
/// there is none.
pub fn marker(text: &str) -> &str {
    let Some(i) = text.find("marker=") else {
        return "";
    };
    let rest = &text[i + "marker=".len()..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The quoted id after `item: "` in `text`, a self backlog item's (its
/// objective names it so; theseus-pw1q.16's live check); empty when none.
pub fn item(text: &str) -> &str {
    let Some(i) = text.find("item: \"") else {
        return "";
    };
    let rest = &text[i + "item: \"".len()..];
    &rest[..rest.find('"').unwrap_or(0)]
}

/// `{marker}` in every string of `v` made the run's marker.
pub fn fill(v: &Value, marker: &str) -> Value {
    fill_word(v, "{marker}", marker)
}

/// `from` in every string of `v` made `to`.
pub fn fill_word(v: &Value, from: &str, to: &str) -> Value {
    match v {
        Value::String(s) => Value::String(s.replace(from, to)),
        Value::Array(a) => Value::Array(a.iter().map(|x| fill_word(x, from, to)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), fill_word(x, from, to)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The step counts the tool results since the opening text, and a
    /// reminder riding beside a result does not open a new turn.
    #[test]
    fn the_step_is_the_tool_results_since_the_opening_text() {
        let req = json!({"messages": [
            {"role": "user", "content": "an earlier turn"},
            {"role": "assistant", "content": "ok"},
            {"role": "user", "content": [{"type": "text", "text": "fix it marker=Q7XK2P please"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "a", "name": "Read", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "x"},
                                          {"type": "text", "text": "<system-reminder>r</system-reminder>"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "b", "name": "Bash", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "b", "content": "y"}]},
        ]});
        let (text, step) = opening_text(&req);
        assert_eq!(text, "fix it marker=Q7XK2P please");
        assert_eq!(step, 2);
        assert_eq!(marker(&text), "Q7XK2P");
        assert_eq!(marker("no marker here"), "");
        let opening_only = json!({"messages": [{"role": "user", "content": "hi marker=a-1."}]});
        assert_eq!(
            opening_text(&opening_only),
            ("hi marker=a-1.".to_string(), 0)
        );
        assert_eq!(marker("hi marker=a-1."), "a-1");
        assert_eq!(opening_text(&json!({})), (String::new(), 0));
    }

    /// Claude Code's shape: a new prompt merged after the last turn's
    /// result, a reminder before it, and reminders beside later results.
    #[test]
    fn a_prompt_merged_after_a_result_opens_the_turn() {
        let req = json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": "<system-reminder>ctx</system-reminder>"},
                                          {"type": "text", "text": "first marker=A1"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "a", "name": "Read", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "x"},
                                          {"type": "text", "text": "second marker=B2"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "b", "name": "Bash", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "b", "content": "y"},
                                          {"type": "text", "text": "<system-reminder>r</system-reminder>"}]},
        ]});
        assert_eq!(opening_text(&req), ("second marker=B2".to_string(), 1));
        // Two prompts merged into one message: the last is the turn's.
        let two = json!({"messages": [{"role": "user", "content": [
            {"type": "text", "text": "fifth marker=E5"}, {"type": "tool_result", "tool_use_id": "e", "content": ""},
            {"type": "text", "text": "sixth marker=F6"}]}]});
        assert_eq!(opening_text(&two).0, "sixth marker=F6");
        // The result merged into the prompt's own message, after it.
        let merged = json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": "third marker=C3"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "c", "name": "Bash", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "b", "content": "y"},
                                          {"type": "text", "text": "fourth marker=D4"},
                                          {"type": "tool_result", "tool_use_id": "c", "content": "z"}]},
        ]});
        assert_eq!(opening_text(&merged), ("fourth marker=D4".to_string(), 1));
    }

    #[test]
    fn a_marker_fills_every_string() {
        let v = json!({"text": "ok-{marker}", "input": {"command": "echo {marker}", "n": 3}});
        let f = fill(&v, "M1");
        assert_eq!(f["text"], "ok-M1");
        assert_eq!(f["input"]["command"], "echo M1");
        assert_eq!(f["input"]["n"], 3);
    }

    #[test]
    fn the_item_is_the_quoted_id_after_item() {
        let text =
            "Fix it, and call self.propose_change { item: \"tsk_01ab\", issue: <the issue> }.";
        assert_eq!(item(text), "tsk_01ab");
        assert_eq!(item("no item here"), "");
        let v = fill_word(&json!({"item": "{item}"}), "{item}", item(text));
        assert_eq!(v["item"], "tsk_01ab");
    }
}
