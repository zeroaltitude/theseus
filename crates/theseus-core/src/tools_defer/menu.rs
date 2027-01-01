//! The tools menu (issue 137): every tool a place may use that a fresh context does not load, named in the tools
//! note, one line a group (`group: name, name, ...`), so the model knows what there is without the tools' full
//! definitions in its request.
//!
//! - **Byte-stable**: the groups sorted by name and each group's tools sorted, from the place's kept catalog, so
//!   it changes only when the catalog does (a tool registered, an MCP server's list, the place rule).
//! - **A gloss of ten words or fewer** only after the names that misled: on 276 invented requests over 138 tools a
//!   small model picked the wrong tool from the name alone, and the right one from ten words, for the tools in
//!   [`GLOSS`] (the build 264 report's measurement). Every other name stands alone.
//! - **One sentence** says how a listed tool loads: name it to `tools_find` (or `tools_describe`), and it loads
//!   for the conversation, natively, and stays loaded.
//!
//! What is left out: the groups the place loads in full (`[tools.defer] always_loaded`), the ones that never hide
//! (`other`, and `tools` itself), and the groups listed in brief (`[tools] terse`), which the request lists.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::family;

/// The tools whose name alone misled (wire names): on the saved requests a small model's pick from the names was
/// wrong for at least one of a tool's two requests and right from ten words. Computed from
/// `menu-eval2.json` (Haiku, condition A wrong and condition B right); the tools of the groups a fresh context
/// loads, and the chat acts (never in a catalog), are among them and never reach the menu.
pub const GLOSS: &[&str] = &[
    "aws_call",
    "aws_describe",
    "aws_inventory",
    "aws_logs_tail",
    "aws_stack_plan",
    "card_observed",
    "chat_allow_held_call",
    "chat_answer_question",
    "chat_import_sync",
    "code_read",
    "config_propose_file",
    "config_read_file",
    "config_undo",
    "context_history",
    "defcon_ack",
    // Not of the measurement: nothing in its name says that it is for new files alone (build 323).
    "draft_files",
    "drive_find",
    "drive_read",
    "fs_edit",
    "fs_patch",
    "fs_read",
    "fs_stat",
    "gmail_read",
    "import_notes",
    "look_classifications",
    "look_theseus",
    "look_vault",
    "look_work",
    "lsp_definition",
    "lsp_rename",
    "ontology_proposals_offer",
    "owner_ask",
    "proc_sudo",
    "profile_ask",
    "profile_hold",
    "project_attach",
    "project_item_add",
    "self_propose_change",
    "sheets_write",
    "task_close",
    "tools_describe",
];

/// The sentence that heads the menu.
pub const SENTENCE: &str = "Other tools you may use here, by group, are not loaded yet: name one to tools_find (names) or tools_describe and it loads for this conversation, to call in your next step.";

/// What stands after the task tools' names (issue 167): a real model answered "I need to buy milk" with "Noted", and had
/// written nothing down. The tools are out of its sight until it asks for them, so their line says when to.
const TASKS: &str = " (any to-do goes in task_create)";
/// The same for work he wants held: a model asked to pause all tasks tried `task_update` three times and gave up.
const HOLD: &str = " (pause, resume or stop work: work_hold)";

/// The menu's lines for `defs` (a place's catalog), leaving out the `shown` groups (loaded in full, or listed in
/// brief); `gloss` gives a glossed name its ten words. Empty when nothing is left to list.
pub fn lines(
    defs: &[Value],
    shown: &BTreeSet<String>,
    gloss: impl Fn(&str, &Value) -> Option<String>,
) -> String {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in defs {
        let Some(wire) = d.get("name").and_then(Value::as_str) else {
            continue;
        };
        let fam = family::of_wire(wire);
        if !family::hideable(&fam) || shown.contains(&fam) {
            continue;
        }
        let item = match GLOSS.contains(&wire).then(|| gloss(wire, d)).flatten() {
            Some(g) => format!("{wire} ({g})"),
            None => wire.to_string(),
        };
        by.entry(fam).or_default().push(item);
    }
    if by.is_empty() {
        return String::new();
    }
    let mut out = format!("\n- {SENTENCE}");
    for (fam, mut tools) in by {
        tools.sort();
        let says = match tools.iter().any(|t| t == "task_create") {
            true => TASKS,
            false => "",
        };
        let hold = match tools.iter().any(|t| t == "work_hold") {
            true => HOLD,
            false => "",
        };
        out.push_str(&format!("\n  {fam}: {}{says}{hold}", tools.join(", ")));
    }
    out
}

/// `text` (a request's header) without the menu [`lines`] put in it: a quick reply offers no tool, so a menu of
/// tools to load says nothing true there (issue 137; a quick reply's request is as it was before the menu).
pub fn without(text: &str) -> String {
    let head = format!("\n- {SENTENCE}");
    let Some(at) = text.find(&head) else {
        return text.to_string();
    };
    let rest = &text[at + head.len()..];
    let mut end = 0;
    while rest[end..].starts_with("\n  ") {
        end = rest[end + 1..]
            .find('\n')
            .map_or(rest.len(), |i| end + 1 + i);
    }
    format!("{}{}", &text[..at], &rest[end..])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn def(name: &str, desc: &str) -> Value {
        json!({"name": name, "description": desc, "input_schema": {"type": "object"}})
    }

    fn shown() -> BTreeSet<String> {
        ["files", "commands", "look"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// One line a group, groups and names sorted; the loaded groups, `other` and `tools` are not listed; a name
    /// that misled carries its ten words, and no other does.
    #[test]
    fn the_menu_is_one_sorted_line_a_group_with_glosses_where_names_misled() {
        let defs = vec![
            def("wake_move", "Move a wake."),
            def("fs_read", "Read a file."),
            def("aws_whoami", "Who the account is."),
            def("wake_at", "Set a wake."),
            def("aws_call", "Call any AWS API operation with its input."),
            def("look_theseus", "Look at Theseus."),
            def("tools_find", "Find tools."),
            def("something_new", "A tool in no family."),
        ];
        let got = lines(&defs, &shown(), |w, _| Some(format!("ten words for {w}")));
        assert_eq!(
            got,
            format!(
                "\n- {SENTENCE}\n  aws: aws_call (ten words for aws_call), aws_whoami\n  reminders: wake_at, wake_move"
            )
        );
    }

    /// The same catalog in any order makes the same bytes; nothing to list makes nothing.
    #[test]
    fn the_menu_is_byte_stable_and_empty_when_everything_is_loaded() {
        let a = vec![
            def("wake_at", "a"),
            def("channel_post", "b"),
            def("wake_move", "c"),
        ];
        let mut b = a.clone();
        b.reverse();
        let g = |_: &str, _: &Value| None;
        assert_eq!(lines(&a, &shown(), g), lines(&b, &shown(), g));
        assert!(lines(&[def("fs_read", "r"), def("proc_run", "p")], &shown(), g).is_empty());
    }

    /// A header without its menu is the header the menu was put in, byte for byte, whatever follows the menu; a
    /// header with no menu is left as it is.
    #[test]
    fn a_header_without_its_menu_is_as_it_was() {
        let menu = lines(
            &[def("wake_at", "a"), def("aws_call", "b")],
            &shown(),
            |_, _| None,
        );
        for (before, after) in [
            ("- Postures: read.", ""),
            ("- Postures: read.", "\n- A ceiling.\nA card."),
        ] {
            let with = format!("{before}{menu}{after}");
            assert_ne!(with, format!("{before}{after}"));
            assert_eq!(without(&with), format!("{before}{after}"));
            assert_eq!(
                without(&format!("{before}{after}")),
                format!("{before}{after}")
            );
        }
    }
}
