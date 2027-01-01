//! `proc.list` and `host.info` played through the whole core (the owner's amendment to #230, 2026-12-05), on the settings rig: the
//! owner's own turn lists what runs and is asked nothing; a task is refused in the tool's own words; the process
//! environment of what it lists is nowhere in the answer, the nodes or the ledger; the tool is in the default
//! loaded set of the owner's places and in no shared one; and a routine's grant can never name it. The listing's
//! own words are `look/machine/tests.rs`; the outside-text hold is `tests_quiet.rs`.

use serde_json::json;

use super::tests::rig;
use super::tests_look::everything;
use crate::node::ResultStatus;

/// A child that sleeps, with a tag in its arguments and a canary in its environment.
struct Sleeper(std::process::Child, String);

impl Sleeper {
    fn spawn(canary: &str) -> Self {
        let tag = format!("proclist-whole-core-tag-{}", std::process::id());
        // `exec -a` makes the tag the program's own first argument: `sleep` takes no operand that is not a time.
        let child = std::process::Command::new("bash")
            .args(["-c", "exec -a \"$0\" sleep 120", &tag])
            .env("THESEUS_MACHINE_CANARY", canary)
            .spawn()
            .expect("bash");
        Self(child, tag)
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The owner's own clean turn lists a running process, and is asked nothing; what the process was started with
/// is in the answer, and what is in its environment is nowhere in the record.
#[tokio::test]
async fn the_owner_lists_a_running_process_and_is_asked_nothing() {
    const CANARY: &str = "ENVIRONMENT-CANARY-b17e5c0d";
    let child = Sleeper::spawn(CANARY);
    let r = rig();
    let sid = r.session();
    r.turn_with("proc_list", &sid, json!({"match": child.1}))
        .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.starts_with(&format!(
            "1 process whose arguments hold \"{}\" (of ",
            child.1
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("{}", child.0.id())) && text.contains(&format!("{} 120", child.1)),
        "{text}"
    );
    assert!(r.asked().is_empty(), "no card: {:?}", r.asked());
    let all = everything(&r, &sid);
    assert!(
        !all.contains(CANARY) && !all.contains("THESEUS_MACHINE_CANARY"),
        "the environment reached the record"
    );
    // The result's meta says how many.
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    let meta = nodes
        .iter()
        .find_map(|(_, n)| match &n.body {
            crate::node::Body::ToolResult { tool, meta, .. } if tool == "proc.list" => {
                Some(meta.clone())
            }
            _ => None,
        })
        .expect("the result");
    assert_eq!(meta["look"], "proc.list");
    assert_eq!(meta["list"]["matched"], 1);
}

/// A task's session is refused, in the tool's own words, and nothing is listed.
#[tokio::test]
async fn a_task_is_not_given_the_list() {
    let r = rig();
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
    r.turn_with("proc_list", &rec.session_id, json!({})).await;
    let (status, text) = r.result(&rec.session_id);
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("proc.list is not for a task's session"),
        "{text}"
    );
    assert!(!text.contains("PID"), "{text}");
}

/// A bad call is the model's mistake, said in words and not run: an unknown key (no one asks for an environment),
/// a limit past the ceiling, an empty name.
#[tokio::test]
async fn a_bad_call_is_refused_in_words() {
    let r = rig();
    for bad in [
        json!({"env": true}),
        json!({"limit": 500}),
        json!({"name": ""}),
    ] {
        let sid = r.session();
        r.turn_with("proc_list", &sid, bad.clone()).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Error, "{bad}: {text}");
        assert!(!text.contains("PID"), "{bad}: {text}");
    }
}

/// The tool is a name `[policy.tools]` takes, in the commands family loaded by default in the owner's own places,
/// never offered to a shared one, and a routine's grant can never name it.
#[test]
fn the_tool_is_named_loaded_by_default_and_never_granted() {
    use crate::tests_first_request::{rig_started, OWNER_SHAPE};
    let cfg =
        "[secrets]\nanthropic_api_key = \"env:A\"\n[policy.tools]\n\"proc.list\" = \"approve\"\n";
    assert!(crate::Config::parse(cfg).is_ok());
    assert!(crate::routine::grant::NEVER.contains(&"proc.list"));
    assert!(crate::routine::grant::NEVER.contains(&"host.info"));
    assert_eq!(crate::tools_defer::family::of_wire("proc_list"), "commands");
    assert_eq!(crate::tools_defer::family::of_wire("host_info"), "commands");
    let (core, _dir) = rig_started(OWNER_SHAPE);
    for place in ["cli", "dm", "task", "headless"] {
        let loaded = core.first_request(place).unwrap().loaded;
        for tool in ["proc_list", "host_info"] {
            assert!(loaded.contains(&tool.to_string()), "{place}: {tool}");
        }
    }
    let channel = core.first_request("channel").unwrap().loaded;
    assert!(
        !channel.contains(&"proc_list".to_string()) && !channel.contains(&"host_info".to_string()),
        "a shared channel is offered the public tools alone"
    );
    // A daemon with no settings file has no looks, as before.
    let (bare, _d) = crate::tests_first_request::rig_of(OWNER_SHAPE);
    let loaded = bare.first_request("cli").unwrap().loaded;
    assert!(
        !loaded.contains(&"proc_list".to_string()) && !loaded.contains(&"host_info".to_string())
    );
}

/// The owner's own clean turn reads the machine, and is asked nothing; a call with anything in it is refused, a
/// task is refused in the tool's own words, and nothing of the daemon's environment is in the answer.
#[tokio::test]
async fn the_owner_reads_the_host_and_a_task_is_refused() {
    let r = rig();
    let sid = r.session();
    r.turn_with("host_info", &sid, json!({})).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    for part in ["Time: ", "Host: ", "Up: ", "Memory: ", "Disks"] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert!(r.asked().is_empty(), "no card: {:?}", r.asked());
    assert!(!everything(&r, &sid).contains("HOME="));
    let sid = r.session();
    r.turn_with("host_info", &sid, json!({"name": "x"})).await;
    assert_eq!(r.result(&sid).0, ResultStatus::Error);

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
    r.turn_with("host_info", &rec.session_id, json!({})).await;
    let (status, text) = r.result(&rec.session_id);
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("host.info is not for a task's session"),
        "{text}"
    );
}

/// A task his request did not lead to is told not to call what the wall would refuse it; the conversation beside
/// it is not, and both are sent the same tools, as the cached header needs.
#[tokio::test]
async fn a_background_session_is_told_what_refuses_it() {
    let r = rig();
    let parent = r.session();
    let mut rec =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent.clone(),
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    for (sid, task) in [(&parent, false), (&rec.session_id, true)] {
        let before = r.whole_requests().len();
        r.turn_with("time_wait", sid, json!({"secs": 1})).await;
        let sent = r.whole_requests()[before].clone();
        assert_eq!(sent.contains("so do not call them"), task, "{sent}");
    }
}
