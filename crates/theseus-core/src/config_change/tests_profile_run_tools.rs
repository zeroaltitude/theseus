//! A minimal tool set (issue 132) through the whole core: `profile.run`'s own list and a profile's `tools` narrow what a
//! handed task is OFFERED; a name that is not a tool, or one the profile does not offer, is refused and nothing starts;
//! and the agent's call to a tool outside its set is answered in plain words, not run.

use serde_json::json;

use super::tests::{rig, rig_with, Rig};
use crate::node::{Body, ResultStatus};

const PLACE: &str = "dm:4100000000000000001";
const REPORT: &str = "Read the notes: three lines.";
const WORK: &str = "AGENT: read the notes file and report what it says";

/// The tasks of the conversation `sid`.
fn tasks(r: &Rig, sid: &str) -> Vec<theseus_kernel::Execution> {
    let rec: crate::session::SessionRecord = r.core.store.get_session(sid).unwrap().unwrap();
    r.core.kernel.tasks(rec.execution_id.as_deref()).unwrap()
}

/// The text of the result of the call `call` in the session `sid`.
fn result_in(r: &Rig, sid: &str, call: &str) -> Option<(ResultStatus, String)> {
    r.core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match &n.body {
            Body::ToolResult {
                tool_use_id,
                status,
                content,
                parts,
                ..
            } if tool_use_id == call => Some((
                *status,
                crate::tests_places::kept_text(&r.core, content.clone(), parts),
            )),
            _ => None,
        })
}

/// The handed task is offered its list alone, and the asking turn's words say so; the request of the asking
/// conversation itself keeps every tool.
#[tokio::test]
async fn a_task_handed_with_a_list_is_offered_those_tools_alone() {
    let r = rig();
    r.agents_report(REPORT, None);
    let sid = r.session_at(PLACE);
    let input = json!({"profile": "haiku", "work": WORK, "tools": ["fs.read", "fs.list"]});
    r.steps(&sid, vec![("profile_run", input)]).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("It is offered only fs.list, fs.read."),
        "{text}"
    );
    let offered = r.agent_tools();
    assert!(!offered.is_empty(), "the agent was asked");
    for tools in &offered {
        assert_eq!(tools, &["fs_list", "fs_read"], "{offered:?}");
    }
    let ts = tasks(&r, &sid);
    assert_eq!(
        crate::tool_allow::task_list(&r.core.store, &ts[0].session_id),
        Some(vec!["fs.list".to_string(), "fs.read".to_string()]),
        "kept in the frame that opened the task"
    );
    let asking = r.sent();
    assert!(
        asking.iter().all(|q| q.tools.len() > 2),
        "the conversation keeps its own set"
    );
}

/// A name that is not a tool is refused, said, and nothing is started: never ignored.
#[tokio::test]
async fn a_name_that_is_not_a_tool_is_refused_and_nothing_starts() {
    let r = rig();
    r.agents_report(REPORT, None);
    let sid = r.session_at(PLACE);
    let input = json!({"profile": "haiku", "work": WORK, "tools": ["fs.read", "fs.reed"]});
    r.steps(&sid, vec![("profile_run", input)]).await;
    let (status, text) = r.result(&sid);
    assert_ne!(status, ResultStatus::Ok, "{text}");
    assert!(text.contains("fs.reed is not a tool"), "{text}");
    assert!(text.contains("Nothing was started"), "{text}");
    assert!(tasks(&r, &sid).is_empty(), "no task opened");
    assert!(r.agent_tools().is_empty(), "no agent was asked");
}

/// The agent calls a tool outside its set: the call is answered, not run, in words that name the set and why; the task
/// goes on and reports.
#[tokio::test]
async fn a_call_outside_the_set_is_refused_in_plain_words() {
    let r = rig();
    r.agents_report(REPORT, None);
    r.agents_call("fs_write", json!({"path": "notes.txt", "content": "x"}));
    let sid = r.session_at(PLACE);
    let input = json!({"profile": "haiku", "work": WORK, "tools": ["fs.read"]});
    r.steps(&sid, vec![("profile_run", input)]).await;
    let ts = tasks(&r, &sid);
    assert_eq!(ts.len(), 1);
    let (status, said) = result_in(&r, &ts[0].session_id, "ag1").expect("the call was answered");
    assert_eq!(status, ResultStatus::Cancelled, "{said}");
    assert_eq!(
        said,
        "Not run: fs.write is not offered in this turn: it was offered fs.read only (this task's own list)."
    );
    let (_, text) = r.result(&sid);
    assert!(
        text.contains("1 of 1 tasks reported"),
        "the task went on and reported: {text}"
    );
}

/// A profile's `tools` narrows every turn on it: a task handed to it with no list is offered that set, and a list
/// that names a tool the profile does not offer is refused before anything starts.
#[tokio::test]
async fn a_profiles_tools_narrow_its_tasks_and_bound_a_tasks_own_list() {
    let r = rig_with(|cfg, _| cfg.set_profile_tools("haiku", &["fs.read", "fs.list", "fs.grep"]));
    r.agents_report(REPORT, None);
    let sid = r.session_at(PLACE);
    let bad = json!({"profile": "haiku", "work": WORK, "tools": ["fs.read", "proc.run"]});
    r.steps(&sid, vec![("profile_run", bad)]).await;
    let (status, text) = r.result(&sid);
    assert_ne!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("the profile haiku offers its turns only fs.read, fs.list, fs.grep (its `tools`), so a task on it \
                       cannot be given proc.run"),
        "{text}"
    );
    assert!(tasks(&r, &sid).is_empty(), "no task opened");
    r.steps(
        &sid,
        vec![("profile_run", json!({"profile": "haiku", "work": WORK}))],
    )
    .await;
    let offered = r.agent_tools();
    assert!(!offered.is_empty(), "the agent was asked");
    for tools in &offered {
        assert_eq!(tools, &["fs_grep", "fs_list", "fs_read"], "{offered:?}");
    }
}

/// The review's first finding (issue 132): a name the fit maps to a tool (`bash` with a `command` runs as `proc.run`)
/// is judged as that tool, so a task offered fs.read alone cannot reach a shell by calling one that does not exist.
#[tokio::test]
async fn a_shell_name_the_fit_maps_to_proc_run_is_refused_as_proc_run() {
    let r = rig();
    r.agents_report(REPORT, None);
    r.agents_call("bash", json!({"command": "ls"}));
    let sid = r.session_at(PLACE);
    let input = json!({"profile": "haiku", "work": WORK, "tools": ["fs.read"]});
    r.steps(&sid, vec![("profile_run", input)]).await;
    let ts = tasks(&r, &sid);
    let (status, said) = result_in(&r, &ts[0].session_id, "ag1").expect("the call was answered");
    assert_eq!(status, ResultStatus::Cancelled, "{said}");
    assert!(
        said.contains("Not run: proc.run is not offered in this turn: it was offered fs.read only"),
        "{said}"
    );
    assert!(!said.contains("Exit code"), "nothing ran: {said}");
}

/// The review's third finding (issue 132): every tool this daemon registers is a name a profile's `tools` may give,
/// the chat acts included; an MCP tool must name a server the config declares.
#[tokio::test]
async fn every_registered_tool_is_a_name_a_profile_may_give() {
    let r = rig();
    let doc = |names: &str| {
        format!(
            "[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n[profiles.small]\nmodel = \"claude-haiku-5-5\"\n\
             tools = [{names}]\n"
        )
    };
    let missing: Vec<&str> = (r.core.tools.registry.all())
        .map(|t| t.name())
        .filter(|n| crate::Config::parse(&doc(&format!("{n:?}"))).is_err())
        .collect();
    assert!(
        missing.is_empty(),
        "registered, but not a name a profile may give: {missing:?}"
    );
    for n in crate::chat_acts::NAMES {
        assert!(crate::Config::parse(&doc(&format!("{n:?}"))).is_ok(), "{n}");
    }
    let e = crate::Config::parse(&doc("\"mcp:nowhere/search\"")).unwrap_err();
    assert!(format!("{e:#}").contains("which is not a tool"), "{e:#}");
}
