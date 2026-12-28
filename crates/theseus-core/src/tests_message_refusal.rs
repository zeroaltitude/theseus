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
