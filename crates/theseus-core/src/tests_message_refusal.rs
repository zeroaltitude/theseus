//! `task.message`'s "no" is its answer to the model, not a fault of ours: a message to a task that has ended, or to
//! none, fails its call in words, and the call's `action.failed` row says `refused`, so the nightly read files no
//! cause for it.

use serde_json::json;

use crate::tests_check::{maker, parent_session, rig_menu, rows, turn};

#[tokio::test]
async fn a_message_to_an_ended_task_or_to_none_is_a_refusal_on_the_ledger() {
    let r = rig_menu();
    let sid = parent_session(&r.core);
    let done = maker(&r, &sid).await;
    let ended = crate::task::short(&done.session_id);
    for (n, (to, words)) in [
        (ended.as_str(), "has ended (complete)"),
        ("zzzzzz", "no task is named"),
        ("zzzzzz", "None of them is running."),
    ]
    .into_iter()
    .enumerate()
    {
        let call = json!({"to": to, "text": "Count the terns too."});
        turn(&r.core, &sid, &format!("MSG {call}")).await;
        let failed: Vec<_> = rows(&r.core, "action.failed")
            .into_iter()
            .filter(|x| x.data["producer"] == "async:task.message")
            .collect();
        assert_eq!(failed.len(), n + 1, "{failed:?}");
        let row = &failed[n].data;
        assert!(
            (row["detail"]["error"].as_str()).is_some_and(|e| e.contains(words)),
            "{row}"
        );
        assert_eq!(row["failure"], "refused", "{row}");
    }
    assert!(rows(&r.core, "task.messaged").is_empty(), "nothing is sent");
}

/// A task of another conversation is said to be out of scope, not unknown.
#[tokio::test]
async fn a_message_to_another_conversations_task_says_it_is_out_of_scope() {
    let r = rig_menu();
    let theirs = maker(&r, &parent_session(&r.core)).await;
    let mine = parent_session(&r.core);
    let call =
        json!({"to": crate::task::short(&theirs.session_id), "text": "Count the terns too."});
    turn(&r.core, &mine, &format!("MSG {call}")).await;
    let failed = rows(&r.core, "action.failed");
    assert!(
        failed.iter().any(|x| (x.data["detail"]["error"].as_str())
            .is_some_and(|e| e.contains("out of this session's scope"))),
        "{failed:?}"
    );
}
