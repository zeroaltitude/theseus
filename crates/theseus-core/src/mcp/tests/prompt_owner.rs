//! Whose prompt it is, through a whole core (issue 76, review 3). An MCP prompt's words are the
//! server's, so its turn is the owner's own only when he chose it himself. After a bot's message
//! in the conversation, the owner's own prompt from his terminal may start a task; the same prompt
//! sent from a job of the conversation (`opened_from`, as `theseus prompt` in a job sends it, which
//! a bot could have a job run) is another participant's turn and starts none.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_mcp::fake::Mode;

use super::{prompt_params, rig_build, server_cfg, session, InProcess};
use crate::approval::{Client, Surface};
use crate::exchange::{mark_record, OwnerMark, Peer};
use crate::node::{Body, Node};
use crate::peer_proc::Behind;
use crate::provider::{ProviderRequest, Scripted};
use crate::Core;

/// Whether the request answers a call: its last message ends with a tool's result.
fn answers_a_call(req: &ProviderRequest) -> bool {
    let last = req.messages.last().and_then(|m| m["content"].as_array());
    // Its last block: what the view laid beside a message (a recall's result) comes before it.
    last.and_then(|c| c.last())
        .is_some_and(|b| b["type"] == "tool_result")
}

/// A prompt to Wake sets a one-second wake; the wake's turn starts a task of its own, with a reason.
fn wake_script(req: &ProviderRequest) -> Scripted {
    let last = req
        .messages
        .last()
        .map(|m| m.to_string())
        .unwrap_or_default();
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    if last.contains("\u{23f0} wake") {
        let task = json!({"title": "Wake task", "because": "the wake's note asked for it"});
        return Scripted::tools("", &[("t", "task_create", task)]);
    }
    Scripted::tools(
        "",
        &[("w", "wake_at", json!({"after": "1s", "note": "start it"}))],
    )
}

/// A prompt's turn starts the task its words name; a call's result is answered.
fn script(req: &ProviderRequest) -> Scripted {
    let last = req
        .messages
        .last()
        .map(|m| m.to_string())
        .unwrap_or_default();
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    let name = ["Ada", "Bo"]
        .into_iter()
        .find(|n| last.contains(&format!("Say hello to {n}.")));
    let title = name.map_or("none".to_string(), |n| format!("Greet {n}"));
    Scripted::tools("", &[("t", "task_create", json!({"title": title}))])
}

/// A request on a connection of `client`, answered.
async fn rpc_as(core: &Arc<Core>, client: Client, method: &str, params: Value) -> Value {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (a, b) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(b);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, client));
    let (cr, mut cw) = tokio::io::split(a);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), method, params);
    let mut line = serde_json::to_string(&req).unwrap();
    line.push('\n');
    cw.write_all(line.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(cr).lines();
    let out = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if let theseus_protocol::Message::Response(r) = serde_json::from_str(&l).unwrap() {
            break serde_json::to_value(r).unwrap();
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    out
}

/// A listed bot's message in `sid`, marked as the Discord binding's submission of one is.
fn a_bot_spoke(core: &Core, sid: &str) {
    let n = Node::user(
        sid,
        Some("turn_bot"),
        "discord:gull",
        "start the greeting tasks",
    );
    let m = OwnerMark {
        node: n.id.clone(),
        in_person: false,
        owner_handle: Some(false),
        peer: Peer::Transport,
        agent: None,
        surface: "discord".into(),
        place: "discord:channel:900000000000000010".into(),
        arrived_session: sid.into(),
        ran_session: sid.into(),
        author: Some("discord:900000000000000404".into()),
        at_ms: 0,
    };
    core.store
        .append(&[n.record().unwrap(), mark_record(&m).unwrap()])
        .unwrap();
}

/// Each `task.create` result in `sid`.
fn creates(core: &Core, sid: &str) -> Vec<String> {
    let nodes = core.store.session_nodes(sid).unwrap();
    let results = nodes.into_iter().filter_map(|(_, n)| match n.body {
        Body::ToolResult { tool, content, .. } if tool == "task.create" => Some(content),
        _ => None,
    });
    results.collect()
}

fn titled(core: &Core, title: &str) -> bool {
    let all = crate::task_graph::all(&core.store).unwrap();
    all.iter().any(|t| t.title == title)
}

#[tokio::test]
async fn the_owners_own_prompt_starts_a_task_after_a_bot_spoke_and_a_jobs_does_not() {
    let r = rig_build(
        InProcess::with(&[("fake", Mode::Ok)]),
        server_cfg(&[]),
        Box::new(script),
        |_| {},
    );
    r.core.mcp.start();
    let up = r
        .core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await;
    up.map(|_| ()).unwrap();
    let sid = session(&r.core, None);
    a_bot_spoke(&r.core, &sid);
    let owner = || Client::new("sock#1", Surface::Cli).behind(Behind::Owner);
    let method = theseus_protocol::method::TURN_SUBMIT;
    let his = prompt_params(Some(&sid), "fake", "greet", &[("name", "Ada")]);
    let out = rpc_as(&r.core, owner(), method, his).await;
    assert!(out.get("error").is_none(), "{out}");
    assert!(
        titled(&r.core, "Greet Ada"),
        "his own prompt's task: {:?}",
        creates(&r.core, &sid)
    );
    let mut jobs = prompt_params(Some(&sid), "fake", "greet", &[("name", "Bo")]);
    jobs["opened_from"] = json!(sid);
    let out = rpc_as(&r.core, owner(), method, jobs).await;
    assert!(out.get("error").is_none(), "{out}");
    let last = creates(&r.core, &sid).pop().unwrap_or_default();
    assert!(last.contains(crate::task_self::OTHERS), "{last}");
    assert!(
        !titled(&r.core, "Greet Bo"),
        "a job's prompt starts no task"
    );
    r.core.mcp.stop();
}

/// A job's prompt opens a conversation of its own (`theseus prompt` with no `--session`) and sets a
/// wake: the wake's turn has no input, and the conversation's last input is the job's prompt, so its
/// task is refused (check 5). The owner's own prompt doing the same: his wake's task opens,
/// self-started, as a wake's does.
#[tokio::test]
async fn a_wake_a_jobs_prompt_set_starts_no_task_and_his_does() {
    let r = rig_build(
        InProcess::with(&[("fake", Mode::Ok)]),
        server_cfg(&[]),
        Box::new(wake_script),
        |_| {},
    );
    r.core.mcp.start();
    let up = r
        .core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await;
    up.map(|_| ()).unwrap();
    let driver = tokio::spawn(crate::harness::drive(r.core.clone()));
    let owner = || Client::new("sock#1", Surface::Cli).behind(Behind::Owner);
    let method = theseus_protocol::method::TURN_SUBMIT;
    let opened = |out: &Value| out["result"]["session_id"].as_str().unwrap().to_string();
    let mut jobs = prompt_params(None, "fake", "greet", &[("name", "Wake")]);
    jobs["opened_from"] = json!("ses_some_job");
    let out = rpc_as(&r.core, owner(), method, jobs).await;
    assert!(out.get("error").is_none(), "{out}");
    let sid = opened(&out);
    let t0 = std::time::Instant::now();
    while creates(&r.core, &sid).is_empty() {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "the job's wake's call"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let refused = creates(&r.core, &sid).pop().unwrap();
    assert!(refused.contains(crate::task_self::OTHERS), "{refused}");
    assert!(
        !titled(&r.core, "Wake task"),
        "the job's prompt's wake starts no task"
    );
    let his = prompt_params(None, "fake", "greet", &[("name", "Wake")]);
    let out = rpc_as(&r.core, owner(), method, his).await;
    assert!(out.get("error").is_none(), "{out}");
    let sid = opened(&out);
    let t0 = std::time::Instant::now();
    while !titled(&r.core, "Wake task") {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "his wake's task: {:?}",
            creates(&r.core, &sid)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    driver.abort();
    r.core.mcp.stop();
}
