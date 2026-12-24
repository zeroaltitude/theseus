//! A key used by background work is told once, to the notices place, by name
//! and never by value; a conversation's own use is told where it ran
//! (issue 116).
//!
//! Planted: the `tell_key` call taken out of `toolrun.rs`, the task's reads
//! post no note and `a_tasks_use_of_a_key_is_told_once_by_name` reds at its
//! `until`; `first_time` made to return true always, it reds at `notes.len()`.

use serde_json::json;

use crate::provider::Scripted;
use crate::test_support::{turn, until};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, only_task, parent_session, posts, rig, ASK,
};

/// The FYI notes of a key's use in the operator's outbox.
fn key_notes(core: &crate::Core) -> Vec<(String, serde_json::Value)> {
    posts(core, "notice")
        .iter()
        .map(crate::outbox::body_of)
        .filter_map(|b| {
            let t = b["text"].as_str()?.to_string();
            t.contains("A task used one of your keys")
                .then(|| (t, b.clone()))
        })
        .collect()
}

/// A background task reads the token file the daemon was given three times:
/// it runs unasked each time, and the owner is told once, as an FYI that goes
/// to the notices place (no `"announce": false`), naming the key and the work
/// and quoting no value. The parent conversation's own read is told in its
/// own notice, not by a note.
#[tokio::test]
async fn a_tasks_use_of_a_key_is_told_once_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let token = dir.path().canonicalize().unwrap().join("op-token");
    std::fs::write(&token, "VALUE-NEVER-TOLD-7c3\n").unwrap();
    let path = token.to_string_lossy().into_owned();
    let read = move |id: &str| (id.to_string(), "fs_read", json!({ "path": path.clone() }));
    let r = rig(
        move |req| {
            let first = first_user(req);
            if first.contains("CHILD: read") {
                if answers_a_call(req) {
                    return Scripted::text("Read it three times.");
                }
                let calls = [read("r1"), read("r2"), read("r3")];
                let calls: Vec<(&str, &str, serde_json::Value)> = calls
                    .iter()
                    .map(|(i, n, v)| (i.as_str(), *n, v.clone()))
                    .collect();
                return Scripted::tools("", &calls);
            }
            if answers_a_call(req) {
                return Scripted::text("Started.");
            }
            Scripted::tools(
                "Starting it.",
                &[(
                    "t_task",
                    "task_create",
                    json!({"brief": "CHILD: read the token", "arrangement": arranged()}),
                )],
            )
        },
        {
            let token = token.clone();
            move |c| {
                c.policy.enforcement = crate::policy::Posture::Open;
                c.op_token_file = Some(token);
            }
        },
    );
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    until("the task's note", || !key_notes(&r.core).is_empty()).await;
    let task = only_task(&r.core, &parent);
    until("the task to finish", || {
        exec(&r.core, &task.id).state.is_terminal()
    })
    .await;
    let notes = key_notes(&r.core);
    assert_eq!(notes.len(), 1, "told once: {notes:?}");
    let (text, body) = &notes[0];
    assert!(
        text.starts_with(crate::owner_note::Kind::Fyi.tag()),
        "{text}"
    );
    assert!(
        text.contains("the 1Password service-account token"),
        "{text}"
    );
    assert!(
        text.contains("A task used one of your keys") && text.contains("-# Details: task "),
        "{text}"
    );
    assert!(!text.contains("VALUE-NEVER-TOLD"), "{text}");
    assert!(
        body.get(crate::outbox::ANNOUNCE_KEY).is_none(),
        "an FYI for the notices place: {body}"
    );
    assert!(
        posts(&r.core, "card").is_empty(),
        "a key never makes a card"
    );
}

/// The memory is per piece of work and per key.
#[test]
fn each_work_and_key_is_told_once() {
    assert!(super::first_time("ses_kt_a", "gh got GH_TOKEN"));
    assert!(!super::first_time("ses_kt_a", "gh got GH_TOKEN"));
    assert!(super::first_time(
        "ses_kt_a",
        "the 1Password service-account token"
    ));
    assert!(super::first_time("ses_kt_b", "gh got GH_TOKEN"));
    let w = super::words("ses_kt_a", "gh got GH_TOKEN");
    assert!(
        w.contains("What it used: gh got GH_TOKEN.") && w.contains("not shown"),
        "{w}"
    );
}
