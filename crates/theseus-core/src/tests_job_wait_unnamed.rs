//! A `job_wait` that names no job waits for the session's one running job,
//! and with none says so: neither is invalid input. Nor is a wait of 0 s.
//! Nor is one sent beside the `proc.run` that starts the job it names.

use std::sync::Arc;

use serde_json::json;
use theseus_protocol::SessionKind;

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// One turn of `script` on a new conversation, `proc.run` in process with a
/// notice; each call's result, in order.
async fn results(script: Vec<Scripted>) -> Vec<(ResultStatus, String)> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap();
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), &rec.session_id, None);
    let res = core
        .runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some("go".into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap();
    core.store
        .session_nodes(&res.session_id)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult {
                status,
                content,
                late: false,
                ..
            } => Some((status, content)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_wait_with_no_job_waits_for_the_one_that_runs() {
    let job = json!({"argv": ["sh", "-c", "sleep 0.3; echo finished-here"], "background": true});
    let got = results(vec![
        Scripted::tools("Starting.", &[("t1", "proc_run", job)]),
        Scripted::tools(
            "Waiting.",
            &[("t2", "job_wait", json!({"timeout_secs": 20}))],
        ),
        Scripted::text("It ran."),
    ])
    .await;
    assert_eq!(got[1].0, ResultStatus::Ok, "{}", got[1].1);
    assert!(got[1].1.contains("finished-here"), "{}", got[1].1);
}

#[tokio::test]
async fn a_wait_beside_the_run_that_starts_its_job_waits_for_it() {
    let job = json!({"argv": ["sh", "-c", "sleep 0.3; echo finished-here"], "background": true});
    let got = results(vec![
        Scripted::tools(
            "Starting and waiting.",
            &[
                ("t1", "proc_run", job),
                ("t2", "job_wait", json!({"job": "j1", "timeout_secs": 20})),
                ("t3", "job_wait", json!({"job": "j2"})),
            ],
        ),
        Scripted::text("It ran."),
    ])
    .await;
    // The two waits end in either order.
    assert!(
        got.iter()
            .all(|(status, text)| *status != ResultStatus::Error
                && !text.starts_with("Invalid input")),
        "{got:?}"
    );
    assert!(
        got[1..]
            .iter()
            .any(|(_, text)| text.starts_with("This session has no job j2:")),
        "{got:?}"
    );
    assert!(
        got[1..]
            .iter()
            .any(|(_, text)| text.starts_with("[exit code 0")),
        "{got:?}"
    );
}

#[tokio::test]
async fn a_wait_with_no_job_running_says_so() {
    let got = results(vec![
        Scripted::tools(
            "Waiting.",
            &[("t1", "job_wait", json!({"job": "", "timeout_secs": 0}))],
        ),
        Scripted::text("Nothing to wait for."),
    ])
    .await;
    assert_eq!(got[0].0, ResultStatus::Ok, "{}", got[0].1);
    assert_eq!(got[0].1, "No job of this session is running.");
}
