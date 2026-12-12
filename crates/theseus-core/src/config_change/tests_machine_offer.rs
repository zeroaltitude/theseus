//! What a request offers of `proc.list` and `host.info`: the owner's own session is offered them, and a task's
//! session, which the looks' wall refuses on every call, is not (the cause `action.failed:async:host.info`: a task
//! called a tool its request offered and was refused each time).

use serde_json::json;

use super::tests::rig;

/// The tool names of the requests of the turn that has just run.
fn offered(r: &super::tests::Rig) -> Vec<String> {
    r.sent()
        .last()
        .expect("the turn asked the model with tools")
        .tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

fn task_session(r: &super::tests::Rig) -> String {
    let parent = r.session();
    let mut rec =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    rec.session_id
}

/// The owner's own turn is offered both tools (so the next test is not vacuous), and a task's turn is offered
/// neither, while it is still offered the rest of the commands family it may use.
#[tokio::test]
async fn a_task_is_not_offered_the_machine_looks_and_the_owner_is() {
    let r = rig();
    let owner = r.session();
    r.turn_with("host_info", &owner, json!({})).await;
    let tools = offered(&r);
    for tool in ["host_info", "proc_list"] {
        assert!(tools.contains(&tool.to_string()), "{tool} in {tools:?}");
    }

    let task = task_session(&r);
    r.turn_with("host_info", &task, json!({})).await;
    let tools = offered(&r);
    for tool in ["host_info", "proc_list"] {
        assert!(!tools.contains(&tool.to_string()), "{tool} in {tools:?}");
    }
    assert!(
        tools.contains(&"proc_run".to_string()),
        "a task keeps its other tools: {tools:?}"
    );
}
