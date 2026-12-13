//! On a China-origin model a call that would put a key's value into the
//! context is refused, not asked (issue 116, line 2; the owner's standing
//! rule on confidential content). Planted: the `cn` arm taken out of
//! `decided_or_walled`, the `glm` turn below reads the token and the
//! assertion on its result reds.

use std::sync::Arc;

use serde_json::json;
use theseus_protocol::SessionKind;

use crate::bus::EventSink;
use crate::node::ResultStatus;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

const DECOY: &str = "DECOY-TOKEN-VALUE-51c2";

fn reads(path: &str) -> Vec<Scripted> {
    vec![
        Scripted::tools("", &[("k1", "fs_read", json!({ "path": path }))]),
        Scripted::text("Done."),
    ]
}

/// One turn on `profile` in a new session; the session's id.
async fn turn_on(core: &Arc<Core>, profile: &str) -> String {
    turn_as(core, profile, None).await
}

/// One turn on `profile` with its provider and model chosen over the profile's.
async fn turn_as(core: &Arc<Core>, profile: &str, over: Option<(&str, &str)>) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    let (live, _) = core.live_profile();
    let target = core
        .runner
        .resolve_target(&live, Some(profile), over.map(|o| o.0), over.map(|o| o.1))
        .unwrap();
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some("read the token file".into()),
            target,
            sink: EventSink::new(core.bus.clone(), &sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap();
    sid
}

#[tokio::test]
async fn a_key_is_never_read_into_a_china_origin_models_context() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let token = dir.path().canonicalize().unwrap().join("op-token");
    std::fs::write(&token, format!("{DECOY}\n")).unwrap();
    let path = token.to_string_lossy().into_owned();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Open;
    cfg.op_token_file = Some(token.clone());
    let store = Store::open(&dir.path().join("store")).unwrap();
    let twice = || [reads(&path), reads(&path)].concat();
    let sonnet = Arc::new(FakeProvider::scripted(twice()));
    let glm = Arc::new(FakeProvider::scripted(twice()));
    let mut parts = crate::rpc::Parts::for_tests(cfg, sonnet.clone(), store);
    parts.providers.insert("zai".into(), glm.clone());
    let core = Core::build(parts).unwrap();
    assert_eq!(
        core.cfg.profile_origin("glm", &core.catalog),
        crate::catalog::ModelOrigin::Cn,
        "the test's premise: glm is of China origin"
    );
    let sid = turn_on(&core, "glm").await;
    let rs = crate::tests_task_graph::results(&core, &sid, "fs.read");
    assert_eq!(rs.len(), 1, "{rs:?}");
    assert_ne!(rs[0].0, ResultStatus::Ok, "{rs:?}");
    assert!(rs[0].1.contains("is of China origin"), "{rs:?}");
    assert!(!rs[0].1.contains(DECOY), "{rs:?}");
    assert!(
        core.pending_confirms(&sid).unwrap().is_empty(),
        "refused, not asked"
    );
    let sent = serde_json::to_string(&glm.requests()).unwrap();
    assert!(!sent.contains(DECOY), "the value reached the model");
    // The same read on a model of another origin runs, and is told.
    let sid = turn_on(&core, "sonnet").await;
    let rs = crate::tests_task_graph::results(&core, &sid, "fs.read");
    assert_eq!(rs[0].0, ResultStatus::Ok, "{rs:?}");
    assert!(core.pending_confirms(&sid).unwrap().is_empty());
    // Judged by what the turn runs on, not its profile's name (review r1, B2): the `sonnet`
    // profile moved onto the China-origin model is refused, and the `glm` profile moved onto
    // Anthropic's model runs.
    let sid = turn_as(&core, "sonnet", Some(("zai", "glm-5.3-flash"))).await;
    let rs = crate::tests_task_graph::results(&core, &sid, "fs.read");
    assert!(rs[0].1.contains("is of China origin"), "{rs:?}");
    let sid = turn_as(&core, "glm", Some(("anthropic", "claude-sonnet-5-5"))).await;
    let rs = crate::tests_task_graph::results(&core, &sid, "fs.read");
    assert_eq!(rs[0].0, ResultStatus::Ok, "{rs:?}");
}
