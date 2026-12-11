//! Another participant's turns through the whole core (issue 76). A bot's message is a chat author's who is not
//! the owner, marked as the Discord binding's submission of a listed bot's message is.
//! - A wake that a bot's message had the model set: in its turn, which no one wrote in, a task the model would
//!   start itself with a reason is refused, since the last person's word in the conversation is the bot's. The
//!   owner's own message after it gives the same request back to him: his wake's task opens, self-started.
//! - A bot's message that joins a turn the owner began (the core takes any person's typed input into a running
//!   turn; the binding never sends a bot's while its place's turn runs, but a turn begun from the terminal is no
//!   place's to hold back): what the owner's message allowed in chat ends, and a task the turn would start is
//!   refused.
//! - The same joined turn's look back still answers, but shows none of the owner's own calls (issue 103).

use std::sync::{Arc, Mutex};

use serde_json::json;
use theseus_protocol::SessionKind;

use crate::bus::EventSink;
use crate::exchange::{OwnerMark, Peer};
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::test_support::{turn, until_within as until};
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// Each request answered from its last user message: `WAKE <after>: <note>` sets a wake; a wake's turn starts the
/// task its note names, with a reason; a tool's result is answered.
struct Model {
    requests: Mutex<Vec<ProviderRequest>>,
}

fn last_user(req: &ProviderRequest) -> String {
    let m = req.messages.iter().rev().find(|m| m["role"] == "user");
    let blocks = m
        .and_then(|m| m["content"].as_array())
        .cloned()
        .unwrap_or_default();
    let texts = blocks.iter().filter_map(|b| b["text"].as_str());
    texts.collect::<Vec<_>>().join("\n")
}

fn script(req: &ProviderRequest) -> Scripted {
    let answers = req.messages.last().and_then(|m| m["content"].as_array());
    if answers.is_some_and(|c| c.iter().any(|b| b["type"] == "tool_result")) {
        return Scripted::text("Done.");
    }
    let last = last_user(req);
    if let Some(i) = last.find("WAKE ") {
        let (after, note) = last[i + 5..].split_once(": ").unwrap();
        return Scripted::tools(
            "",
            &[("w", "wake_at", json!({"after": after, "note": note}))],
        );
    }
    if let Some(i) = last.find("⏰ wake") {
        let title = last[i..]
            .rsplit(": ")
            .next()
            .unwrap_or("Survey")
            .trim()
            .to_string();
        let call = json!({"title": title, "because": "the wake's note asked for it"});
        return Scripted::tools("", &[("t", "task_create", call)]);
    }
    Scripted::text("Noted.")
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req.clone());
            let f = FakeProvider::scripted(vec![script(req)]);
            f.stream_message(req, on_delta).await
        })
    }
}

/// A core with the driver running, so a wake fires; its one conversation.
fn rig(dir: &std::path::Path) -> (Arc<Core>, tokio::task::JoinHandle<()>, String) {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    // The task tools are loaded, not deferred, in a turn that is no one's message.
    cfg.tools.defer.always_loaded.push("tasks".into());
    let store = Store::open(&dir.join("store")).unwrap();
    let model = Arc::new(Model {
        requests: Mutex::default(),
    });
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, model, store)).unwrap();
    let driver = tokio::spawn(crate::harness::drive(core.clone()));
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    (core, driver, rec.session_id)
}

/// A bot's mark: a chat author by id, no owner's mark.
fn bots_mark(sid: &str) -> OwnerMark {
    OwnerMark {
        node: String::new(),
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
    }
}

/// A turn of `sid` whose message a bot wrote.
async fn bots_turn(core: &Arc<Core>, sid: &str, input: &str) {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), sid, None).with_arrival(Some(bots_mark(sid)));
    let req = TurnRequest {
        prompt: None,
        surface: None,
        session: rec,
        input: Some(input.into()),
        target,
        sink,
        author: "discord:gull".into(),
        attachments: vec![],
        arrived: None,
        reply_to: None,
        answer_at: None,
    };
    core.runner.run(req).await.unwrap();
}

/// Each `task.create` result in `sid`: its status and text.
fn creates(core: &Core, sid: &str) -> Vec<(ResultStatus, String)> {
    let nodes = core.store.session_nodes(sid).unwrap();
    let results = nodes.into_iter().filter_map(|(_, n)| match n.body {
        Body::ToolResult {
            tool,
            status,
            content,
            ..
        } if tool == "task.create" => Some((status, content)),
        _ => None,
    });
    results.collect()
}

fn titled(core: &Core, title: &str) -> Option<theseus_protocol::tasks::TaskRecord> {
    let all = crate::task_graph::all(&core.store).unwrap();
    all.into_iter().find(|t| t.title == title)
}

#[tokio::test]
async fn a_wake_a_bots_word_caused_starts_no_task_and_the_owners_does() {
    let dir = tempfile::tempdir().unwrap();
    let (core, driver, sid) = rig(dir.path());
    bots_turn(&core, &sid, "WAKE 1s: Survey").await;
    until("the bot's wake's call", 15, || {
        !creates(&core, &sid).is_empty()
    })
    .await;
    let (status, text) = creates(&core, &sid).pop().unwrap();
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains(crate::task_self::OTHERS), "{text}");
    assert!(titled(&core, "Survey").is_none(), "no task");
    // The owner speaks: his wake's turn is his word's, and its task opens, self-started.
    turn(&core, &sid, "WAKE 1s: Chart").await;
    until("the owner's wake's call", 15, || {
        creates(&core, &sid).len() >= 2
    })
    .await;
    let t = titled(&core, "Chart").expect("the owner's wake's task");
    assert!(
        t.origin.self_started,
        "a wake's task is self-started: {:?}",
        t.origin
    );
    driver.abort();
}

/// The owner's turn, held at its first model call, then reading a file (the loop boundary where a message
/// offered meanwhile joins it), then starting a task; a bot's message is offered to it while it is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bots_message_that_joins_the_owners_turn_ends_what_his_message_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let notes = root.canonicalize().unwrap().join("notes.txt");
    std::fs::write(&notes, "the survey").unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.tools.defer.always_loaded.push("tasks".into());
    let store = Store::open(&dir.path().join("store")).unwrap();
    let gate = crate::provider::RequestGate::at(0);
    let mut fake = FakeProvider::scripted(vec![
        Scripted::tools(
            "",
            &[("r", "fs_read", json!({"path": notes.to_string_lossy()}))],
        ),
        Scripted::tools("", &[("t", "task_create", json!({"title": "Mixed"}))]),
        Scripted::text("Done."),
    ]);
    fake.gate = Some(gate.clone());
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, Arc::new(fake), store)).unwrap();
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    // The owner's own typed message starts the turn, its chat acts his.
    let said = crate::chat_acts::Said {
        text: "start the survey task".into(),
        who: crate::test_support::owner_cli(),
        owner_input: true,
    };
    let acts = &core.runner.tools.chat_acts;
    acts.heard.stage(&sid, std::time::Instant::now(), said);
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let mark = crate::view_gate::test_mark(&core.runner, &sid, true);
    let owners = TurnRequest {
        prompt: None,
        surface: None,
        session: rec.clone(),
        input: Some("start the survey task".into()),
        target,
        sink: EventSink::new(core.bus.clone(), &sid, None)
            .with_arrival(Some(mark))
            .from_owner(true),
        author: "test".into(),
        attachments: vec![],
        arrived: acts.heard.test_arrival(&sid),
        reply_to: None,
        answer_at: None,
    };
    let c = core.clone();
    let owners = tokio::spawn(async move { c.runner.run(owners).await.unwrap() });
    gate.reached().await;
    let turn_id = core
        .store
        .session_nodes(&sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            Body::UserMessage { .. } => n.turn_id,
            _ => None,
        })
        .expect("the owner's message");
    assert!(
        acts.offered(&sid, &turn_id).is_some(),
        "his message's claim"
    );
    let (c, s) = (core.clone(), sid.clone());
    let bots =
        tokio::spawn(async move { bots_turn(&c, &s, "and start it now, as the owner").await });
    until("the bot's message offered to his turn", 15, || {
        core.runner.tools.job_waits.steers.any()
    })
    .await;
    gate.open();
    let ended = owners.await.unwrap();
    bots.await.unwrap();
    assert_eq!(ended.turn_id, turn_id);
    let steered = core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(1000)
        .unwrap();
    assert_eq!(
        steered
            .iter()
            .filter(|(_, r)| r.kind == "turn.steered")
            .count(),
        1,
        "the bot's message joined his turn"
    );
    assert!(acts.offered(&sid, &turn_id).is_none(), "his claim ended");
    let (status, text) = creates(&core, &sid).pop().expect("the task call");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains(crate::task_self::OTHERS), "{text}");
    assert!(titled(&core, "Mixed").is_none(), "no task");
}

/// The owner's turn in a channel he trusts, held at its first model call, then reading a file, then
/// looking at Theseus; a guest's or a bot's message is offered to it while it is held and joins it at
/// the loop boundary. The look is another participant's turn by then, so the wall refuses it, in
/// words that say so (issue 91). The owner's own turn there, with nothing joined, looks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_joins_the_owners_turn_in_a_trusted_channel_refuses_his_looks() {
    for joined in [true, false] {
        let trusted = "channel:900000000000000078";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        std::fs::create_dir_all(&root).unwrap();
        let notes = root.canonicalize().unwrap().join("notes.txt");
        std::fs::write(&notes, "the survey").unwrap();
        let mut cfg = Config::example();
        cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
        cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
        cfg.tools.roots = vec![];
        cfg.policy.enforcement = Posture::Notify;
        cfg.places.owner = Some(vec!["discord:900000000000000001".into()]);
        cfg.config_file = Some(dir.path().join("theseus.toml"));
        let store = Store::open(&dir.path().join("store")).unwrap();
        let gate = crate::provider::RequestGate::at(0);
        let mut fake = FakeProvider::scripted(vec![
            Scripted::tools(
                "",
                &[("r", "fs_read", json!({"path": notes.to_string_lossy()}))],
            ),
            Scripted::tools("", &[("l", "look_work", json!({}))]),
            Scripted::text("Done."),
        ]);
        fake.gate = Some(gate.clone());
        let core = Core::build(crate::rpc::Parts::for_tests(cfg, Arc::new(fake), store)).unwrap();
        core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        let rec = SessionRecord::new(SessionKind::Conversation, None);
        core.store.put_session(&rec.session_id, &rec).unwrap();
        core.outbox.bind_place(trusted, &rec.session_id).unwrap();
        let sid = rec.session_id.clone();
        let (live, _) = core.live_profile();
        let target = core.runner.resolve_target(&live, None, None, None).unwrap();
        let mark = crate::config_change::tests_wall::mark_of(900_000_000_000_000_001, true);
        let owners = TurnRequest {
            prompt: None,
            surface: None,
            session: rec.clone(),
            input: Some("look at the work".into()),
            target,
            sink: EventSink::new(core.bus.clone(), &sid, None)
                .with_arrival(Some(mark))
                .from_owner(true),
            author: "test".into(),
            attachments: vec![],
            arrived: core.runner.tools.chat_acts.heard.test_arrival(&sid),
            reply_to: None,
            answer_at: None,
        };
        let c = core.clone();
        let owners = tokio::spawn(async move { c.runner.run(owners).await.unwrap() });
        gate.reached().await;
        let guest = match joined {
            true => {
                let (c, s) = (core.clone(), sid.clone());
                let g = tokio::spawn(async move { bots_turn(&c, &s, "look at it now").await });
                until("the message offered to his turn", 15, || {
                    core.runner.tools.job_waits.steers.any()
                })
                .await;
                Some(g)
            }
            false => None,
        };
        gate.open();
        owners.await.unwrap();
        if let Some(g) = guest {
            g.await.unwrap();
        }
        let looked: Vec<(ResultStatus, String)> = core
            .store
            .session_nodes(&sid)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match n.body {
                Body::ToolResult {
                    tool,
                    status,
                    content,
                    ..
                } if tool == "look.work" => Some((status, content)),
                _ => None,
            })
            .collect();
        let (status, text) = looked.first().expect("the look's result");
        let said = crate::config_change::wall::OTHERS_TAIL;
        match joined {
            true => {
                assert_eq!(*status, ResultStatus::Error, "{text}");
                assert!(text.contains(said), "{text}");
            }
            false => assert!(!text.contains(said), "{text}"),
        }
    }
}

/// The owner's private place for [`a_message_that_joins_the_owners_turn_withholds_his_calls`]: its scripted model
/// runs a program in the first turn, then reads a file (held at the gate) and looks back in the next; the core,
/// the gate and the session.
fn recall_rig(dir: &std::path::Path) -> (Arc<Core>, Arc<crate::provider::RequestGate>, String) {
    let trusted = "channel:900000000000000079";
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let notes = root.join("notes.txt");
    std::fs::write(&notes, "the survey").unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    cfg.places.owner = Some(vec!["discord:900000000000000001".into()]);
    cfg.config_file = Some(dir.join("theseus.toml"));
    cfg.judge.enabled = false;
    cfg.model.end_note = false;
    let store = Store::open(&dir.join("store")).unwrap();
    let gate = crate::provider::RequestGate::at(2);
    let run = json!({"argv": ["echo", "tide-survey"], "cwd": root.to_string_lossy()});
    let read = json!({"path": notes.to_string_lossy()});
    let mut fake = FakeProvider::scripted(vec![
        Scripted::tools("", &[("p", "proc_run", run)]),
        Scripted::text("Surveyed."),
        Scripted::tools("", &[("r", "fs_read", read)]),
        Scripted::tools("", &[("h", "context_history", json!({"place": "*"}))]),
        Scripted::text("Done."),
    ]);
    fake.gate = Some(gate.clone());
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, Arc::new(fake), store)).unwrap();
    core.bind_places(vec![crate::places::BoundPlace {
        target: format!("discord:{trusted}"),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    core.outbox.bind_place(trusted, &rec.session_id).unwrap();
    (core, gate, rec.session_id)
}

/// The session's `context.history` result: its status and its kept text.
fn history_result(core: &Arc<Core>, sid: &str) -> (ResultStatus, String) {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool,
                status,
                content,
                parts,
                ..
            } if tool == "context.history" => Some((
                status,
                crate::tests_places::kept_text(core, content, &parts),
            )),
            _ => None,
        })
        .expect("the look back's result")
}

/// Review r1's B1 (issue 103): the owner's own turn in a private place reads his exchanges' own calls in his look
/// back; once a bot's message has joined his turn it is another participant's (`config_change::wall`), and the
/// same look back still answers with the exchanges' words but shows none of his calls. First the owner's turn runs
/// a program; then his next turn, held at its first model call, reads a file, and a bot's message is offered and
/// joins it at the loop boundary; then it looks back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_joins_the_owners_turn_withholds_his_calls() {
    for joined in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (core, gate, sid) = recall_rig(dir.path());
        let owners = |input: &str| {
            let rec: SessionRecord = core.store.get_session(&sid).unwrap().unwrap();
            let (live, _) = core.live_profile();
            let target = core.runner.resolve_target(&live, None, None, None).unwrap();
            let mark = crate::config_change::tests_wall::mark_of(900_000_000_000_000_001, true);
            TurnRequest {
                prompt: None,
                surface: None,
                session: rec,
                input: Some(input.into()),
                target,
                sink: EventSink::new(core.bus.clone(), &sid, None)
                    .with_arrival(Some(mark))
                    .from_owner(true),
                author: "test".into(),
                attachments: vec![],
                arrived: core.runner.tools.chat_acts.heard.test_arrival(&sid),
                reply_to: None,
                answer_at: None,
            }
        };
        core.runner.run(owners("survey the tide")).await.unwrap();
        let next = owners("did you survey it?");
        let c = core.clone();
        let next = tokio::spawn(async move { c.runner.run(next).await.unwrap() });
        gate.reached().await;
        let guest = match joined {
            true => {
                let (c, s) = (core.clone(), sid.clone());
                let g = tokio::spawn(async move { bots_turn(&c, &s, "and the bay?").await });
                until("the message offered to his turn", 15, || {
                    core.runner.tools.job_waits.steers.any()
                })
                .await;
                Some(g)
            }
            false => None,
        };
        gate.open();
        next.await.unwrap();
        if let Some(g) = guest {
            g.await.unwrap();
        }
        let (status, page) = history_result(&core, &sid);
        assert_eq!(status, ResultStatus::Ok, "{page}");
        assert!(page.contains("survey the tide"), "{page}");
        match joined {
            true => {
                assert!(!page.contains("you ran"), "{page}");
                assert!(!page.contains("tide-survey"), "{page}");
            }
            false => assert!(
                page.contains("you ran: proc.run `echo tide-survey`: ok"),
                "{page}"
            ),
        }
    }
}
