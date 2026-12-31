use serde_json::json;
use theseus_core::rsi::changes::{listed, Brought};

use super::*;
use crate::render::{card, Route};

/// The most a classic message holds.
const MOST: usize = 2000;

fn asked(tool: &str, preview: (&str, &str), what: &str, why: &str) -> ConfirmRequest {
    serde_json::from_value(json!({
        "correlation_id": "act_1", "session_id": "s", "execution_id": "e", "tool": tool, "input": {},
        "reason": "run it: approve", "by": "operator", "requested_at_ms": 1, "expires_at_ms": 2,
        "preview": {"kind": preview.0, "body": preview.1},
        "plain": {"who": "harbour", "what": what, "why": why, "held": "you asked for it",
            "risk": "runs as root", "yes": "", "no": "", "detail": ""},
    }))
    .unwrap()
}

fn install() -> ConfirmRequest {
    let line = format!(
        "set -eu; cd /srv/harbour; install -m755 out/tide /usr/local/bin/tide; {}",
        "sync; ".repeat(20)
    );
    asked(
        "proc.sudo",
        (
            "command",
            &format!("sudo {line}\nin /srv/harbour, as root, with a time limit of 60 s"),
        ),
        "run `set -eu; cd /srv/harbour;…` as root",
        "Install the tide program I just built.",
    )
}

/// A long command is off the card, which says in words what runs, how long it is, how it begins and what it is for; the
/// risk and why it asks stay; one press has all of it.
#[test]
fn a_long_command_is_said_in_words_and_shown_whole_by_the_button() {
    let req = install();
    let c = card(&req, &Route::Here, "").content;
    println!("--- a command's card\n{c}\n---");
    assert!(
        !c.contains("/usr/local/bin/tide") && !c.contains("```"),
        "{c}"
    );
    assert!(c.contains("wants to **run** a command as root, 190 characters long, that begins `set -eu; cd /srv/harbour;"), "{c}");
    assert!(
        c.contains("what it is for, in its own words: Install the tide program I just built."),
        "{c}"
    );
    assert!(c.contains("risk: runs as root · why it asks: "), "{c}");
    assert!(c.contains("**Show code**"), "{c}");
    let h = of(&req).unwrap();
    let (open, more) = h.open(&c, MOST);
    println!("--- shown\n{open}\n---");
    assert!(more.is_empty());
    assert!(open.contains(&req.preview.as_ref().unwrap().body), "{open}");
    assert_eq!(closed(&open), c, "hidden again, it is the card it was");
}

/// A change's lines are off the card, which says how many; one of a line or so stays.
#[test]
fn a_change_is_counted_on_the_card_and_a_short_one_stays() {
    let long = "--- a\n+++ b\n@@ -1,2 +1,3 @@\n-low\n+high\n+tide\n+--- not a name\n";
    let req = asked("fs.edit", ("diff", long), "edit `tide.txt`", "");
    let c = card(&req, &Route::Here, "").content;
    println!("--- an edit's card\n{c}\n---");
    assert!(
        c.contains("The change adds 3 lines and takes out 1: **Show code**"),
        "{c}"
    );
    assert!(!c.contains("+tide"), "{c}");
    let short = "--- a\n+++ b\n@@ -1,1 +1,1 @@\n-low\n+high\n";
    let req = asked("fs.edit", ("diff", short), "edit `tide.txt`", "");
    assert_eq!(of(&req), None);
    assert!(card(&req, &Route::Here, "").content.contains("+high"));
}

/// Neither a fence nor what a reader would not see gets out of the block, and code that holds the words the shown part begins
/// with takes nothing of the card with it.
#[test]
fn nothing_in_the_code_closes_it_or_passes_for_the_card() {
    let body = format!("echo '```'{SHOWN}rm\u{202e} tide\nin /srv");
    let req = asked("proc.run", ("command", &body), "run `echo`", "");
    let c = card(&req, &Route::Here, "").content;
    let (open, _) = of(&req).unwrap().open(&c, MOST);
    assert_eq!(open.matches("```").count(), 2, "{open}");
    assert!(open.contains("\\u{202e}"), "{open}");
    assert_eq!(closed(&open), c);
}

/// What the card has no room for goes to the presser whole, and the card says where it is.
#[test]
fn code_too_long_for_the_card_goes_beside_it_whole() {
    let lines: String = (0..300)
        .map(|i| format!("+line {i} of the tide\n"))
        .collect();
    let req = asked(
        "fs.edit",
        ("diff", &format!("@@ -0,0 +1,300 @@\n{lines}")),
        "edit `tide.txt`",
        "",
    );
    let c = card(&req, &Route::Here, "").content;
    let (open, more) = of(&req).unwrap().open(&c, MOST);
    assert!(
        open.contains(&format!("all of it is in {} messages below", more.len())),
        "{open}"
    );
    let all = more.join("\n");
    assert!(
        (0..300).all(|i| all.contains(&format!("+line {i} of the tide\n"))),
        "{all}"
    );
    assert!(more
        .iter()
        .all(|m| units(m) < MOST && m.matches("```").count() == 2));
    assert_eq!(closed(&open), c);
    // More than one press answers with: it says so.
    let req = asked(
        "fs.edit",
        ("diff", &lines.repeat(20)),
        "edit `tide.txt`",
        "",
    );
    let (_, more) = of(&req).unwrap().open("card", MOST);
    assert_eq!(more.len(), MESSAGES + 1);
    assert!(more[MESSAGES].contains("before you answer"), "{more:?}");
}

fn merge(n: usize) -> ConfirmRequest {
    let all: Vec<Brought> = (0..n)
        .map(|i| Brought {
            name: format!("Task {i}"),
            does: format!("it trims sail {i}"),
        })
        .collect();
    let detail = format!(
        "What: The sails trim.\nWhy: You sleep.\n\nYes publishes this change to main AND installs it.\nIt changes guarded \
         code.\n\n{}\n\nBranch: self/1\n\n{CHANGE_WHOLE}@@ -1 +1 @@\n-slack\n+taut\n```\n\nOn main it is one signed merge.",
        listed("What goes in with it", &all)
    );
    let mut req = asked(OWN_CARD, ("post", &detail), "merge its own fix", "");
    req.plain.as_mut().unwrap().detail = detail;
    req
}

/// A merge's card keeps What, Why and every warning, counts its changes and names the first; the rest of a long list and the
/// code are behind one button.
#[test]
fn a_merge_card_folds_its_code_and_a_long_list_and_nothing_else() {
    let req = merge(9);
    let c = card(&req, &Route::Here, "").content;
    println!("--- a merge's card\n{c}\n---");
    assert!(
        c.starts_with("What: The sails trim.\nWhy: You sleep.\n\nYes publishes"),
        "{c}"
    );
    for want in [
        "It changes guarded code.",
        "(9 changes",
        "Task 0: it trims sail 0",
        "Task 5",
        "and 3 more",
        "3 lines, behind the button",
        "one signed merge",
    ] {
        assert!(c.contains(want), "{want}: {c}");
    }
    assert!(!c.contains("Task 6") && !c.contains("taut"), "{c}");
    let h = of(&req).unwrap();
    assert_eq!(h.label(false), "Show code and list");
    let (open, _) = h.open(&c, MOST);
    assert!(
        open.contains("Task 8: it trims sail 8")
            && open.contains("```diff\n@@ -1 +1 @@\n-slack\n+taut\n```"),
        "{open}"
    );
    assert_eq!(closed(&open), c);
    // A short list stays whole, and a card with neither has no button.
    assert!(card(&merge(7), &Route::Here, "").content.contains("Task 6"));
    // A setting's card hides nothing, whatever stands in it.
    let mut setting = merge(9);
    setting.tool = "config.ack".into();
    assert_eq!(of(&setting), None);
    assert!(card(&setting, &Route::Here, "").content.contains("taut"));
}

/// The post in the owner's DM about a merge folds the same.
#[test]
fn the_needs_you_post_of_a_merge_folds_too() {
    let detail = merge(9).plain.unwrap().detail;
    let post = |folds: bool| {
        let s = json!({"detail": detail, "short": "feed", "folds": folds});
        crate::render::settings::needs_you(&json!({"settings": s}))
            .unwrap()
            .1
    };
    assert!(!post(true).contains("taut") && post(true).contains("and 3 more"));
    assert!(post(false).contains("taut"));
}
