//! The steer (theseus-qu1lc), through the whole core: a person's message sent
//! while a turn runs interrupts that turn's waits and joins it at its next
//! loop, instead of waiting for the turn to end and running as one of its
//! own. Jobs run in process (`InlineLauncher`), as in `tests_job_handles`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_protocol::{SessionKind, TurnSubmitResult};
use tokio::task::JoinHandle;

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::admission::Class;
use crate::turn::TurnRequest;
use crate::{Config, Core};

struct Rig {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    drain: JoinHandle<()>,
    _dir: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.drain.abort();
    }
}

/// A deployment whose `proc.run` runs in process, waiting `sync` seconds,
/// with a drain every 20 ms; `delay_ms` is each model call's latency.
fn rig(script: Vec<Scripted>, sync: u64, delay_ms: u64, edit: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = sync;
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    // Messages are answered as turns here, not judged.
    cfg.memory.mode = crate::config::MemoryMode::Off;
    edit(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let mut fake = FakeProvider::scripted(script);
    fake.delay_ms = delay_ms;
    let fake = Arc::new(fake);
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake.clone(), store)).unwrap();
    let c = core.clone();
    let drain = tokio::spawn(async move {
        loop {
            c.drain_spool();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    Rig {
        core,
        fake,
        drain,
        _dir: dir,
    }
}

fn request(core: &Arc<Core>, session: &SessionRecord, input: &str) -> TurnRequest {
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), &session.session_id, None);
    TurnRequest {
        prompt: None,
        session: session.clone(),
        input: Some(input.into()),
        target,
        sink,
        author: "test".into(),
        attachments: vec![],
        arrived: None,
        reply_to: None,
        answer_at: None,
    }
}

impl Rig {
    /// A new conversation.
    fn session(&self) -> SessionRecord {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        r
    }

    /// A turn of `session` with `input`, running now.
    fn submit(&self, session: &SessionRecord, input: &str) -> JoinHandle<TurnSubmitResult> {
        let core = self.core.clone();
        let rec = core
            .store
            .get_session::<SessionRecord>(&session.session_id)
            .unwrap()
            .unwrap();
        let req = request(&core, &rec, input);
        tokio::spawn(async move { core.runner.run(req).await.unwrap() })
    }

    /// A turn of `session` with `input`, the owner's own words (`EventSink::owner`).
    fn submit_owner(&self, session: &SessionRecord, input: &str) -> JoinHandle<TurnSubmitResult> {
        let core = self.core.clone();
        let rec = core
            .store
            .get_session::<SessionRecord>(&session.session_id)
            .unwrap()
            .unwrap();
        let mut req = request(&core, &rec, input);
        req.sink = req.sink.from_owner(true);
        tokio::spawn(async move { core.runner.run(req).await.unwrap() })
    }

    /// Until the model has been asked `n` times.
    async fn until_calls(&self, n: usize) {
        let t0 = Instant::now();
        while self.fake.requests().len() < n {
            assert!(t0.elapsed() < Duration::from_secs(20), "the model call {n}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Request `i`'s messages, as JSON text.
    fn request(&self, i: usize) -> String {
        serde_json::to_string(&self.fake.requests()[i].messages).unwrap()
    }

    /// The result of call `id` in `session`.
    fn result(&self, session: &str, id: &str) -> (ResultStatus, String, Value) {
        self.core
            .store
            .session_nodes(session)
            .unwrap()
            .into_iter()
            .find_map(|(_, n)| match n.body {
                Body::ToolResult {
                    tool_use_id,
                    status,
                    content,
                    meta,
                    late: false,
                    ..
                } if tool_use_id == id => Some((status, content, meta)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no result for {id}"))
    }

    /// The texts of the session's user messages, in order.
    fn said(&self, session: &str) -> Vec<String> {
        self.core
            .store
            .session_nodes(session)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match n.body {
                Body::UserMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    /// The ledger rows of `kind`.
    fn rows(&self, kind: &str) -> Vec<Value> {
        self.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(10_000)
            .unwrap()
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| r.kind == kind)
            .map(|r| serde_json::to_value(r).unwrap())
            .collect()
    }
}

fn background(argv: &[&str]) -> Value {
    json!({"argv": argv, "background": true})
}

/// The case the owner measured: the model waits on a build with `job_wait`,
/// and a message sent meanwhile is heard at once. The wait returns saying the
/// job still runs and a message arrived; the message is in the very next
/// request, after the wait's result; the job goes on; and the message is
/// written once, by the running turn, which answers it: no second turn runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_during_job_wait_returns_the_wait_and_joins_the_next_request() {
    let r = rig(
        vec![
            Scripted::tools(
                "Starting it.",
                &[("t1", "proc_run", background(&["sleep", "4"]))],
            ),
            Scripted::tools(
                "Waiting.",
                &[("t2", "job_wait", json!({"job": "j1", "timeout_secs": 60}))],
            ),
            Scripted::text("Stopping it."),
        ],
        10,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "build it and wait");
    r.until_calls(2).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let sent = Instant::now();
    let b = r.submit(&s, "cancel it");
    let a = a.await.unwrap();
    let b = b.await.unwrap();
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "answered {:?} after the message, not at the wait's end",
        sent.elapsed()
    );
    let sid = &s.session_id;
    let (status, text, meta) = r.result(sid, "t2");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("still running") && text.contains("Something new came in"),
        "{text}"
    );
    assert_eq!(meta["interrupted_by"], "message");
    assert_eq!(meta["job"], "j1");
    // In the next call's request, after the wait's result.
    let next = r.request(2);
    let (wait, msg) = (next.find("Something new came in"), next.find("cancel it"));
    assert!(wait.is_some() && msg > wait, "{next}");
    // One turn: the same answer to both, one node, no fourth call.
    assert_eq!(
        a.turn_id, b.turn_id,
        "the message was answered by the running turn"
    );
    assert_eq!(r.fake.requests().len(), 3, "no turn of its own");
    assert_eq!(
        r.said(sid),
        ["build it and wait", "cancel it"],
        "written once"
    );
    assert_eq!(r.rows("turn.steered").len(), 1);
    // The job goes on, and its end still arrives by itself.
    let job = r
        .core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool_use_id,
                correlation_id,
                ..
            } if tool_use_id == "t1" => correlation_id,
            _ => None,
        })
        .expect("the job's call");
    let action = r.core.kernel.action(&job).unwrap().unwrap();
    assert_eq!(
        action.state,
        theseus_kernel::ActionState::Dispatched,
        "it runs on"
    );
    // Its end still arrives by itself, for the turn after this one.
    let t0 = Instant::now();
    let ended = loop {
        let a = r.core.kernel.action(&job).unwrap().unwrap();
        if a.state == theseus_kernel::ActionState::Succeeded {
            break a;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "the job's end {:?}",
            a.state
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let exec = r
        .core
        .kernel
        .execution(&ended.execution_id)
        .unwrap()
        .unwrap();
    assert!(
        exec.queued_results.contains(&job),
        "{:?}",
        exec.queued_results
    );
}

/// Two messages sent during one model call wait for that call's boundary,
/// which the call never loses, and join in the order they arrived.
///
/// Not scaled by the machine's slowness (theseus-20): the premise is that `echo` ends under the product's
/// `STEER_AFTER` (1 s), which is the product's constant, not this test's limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_sent_during_a_model_call_wait_for_its_boundary_in_order() {
    let r = rig(
        vec![
            Scripted::tools(
                "Looking.",
                &[("t1", "proc_run", json!({"argv": ["echo", "hi"]}))],
            ),
            Scripted::text("Done."),
        ],
        10,
        700,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "look");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let first = r.submit(&s, "first thing");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let second = r.submit(&s, "second thing");
    let (a, first, second) = (
        a.await.unwrap(),
        first.await.unwrap(),
        second.await.unwrap(),
    );
    assert_eq!(
        (a.turn_id.as_str(), first.turn_id.as_str()),
        (a.turn_id.as_str(), a.turn_id.as_str())
    );
    assert_eq!(
        second.turn_id, a.turn_id,
        "answered once, by the running turn"
    );
    let sid = &s.session_id;
    // The first call went out without them; the second has both, in order.
    assert!(!r.request(0).contains("first thing"));
    let next = r.request(1);
    let (one, two) = (next.find("first thing"), next.find("second thing"));
    assert!(one.is_some() && two > one, "{next}");
    assert_eq!(r.fake.requests().len(), 2);
    assert_eq!(r.said(sid), ["look", "first thing", "second thing"]);
    // A command the message found short still gave its result.
    let (status, text, _) = r.result(sid, "t1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
}

/// The turn's own foreground wait yields the same way: the command goes to
/// the background as when its bound passes, the result says a message
/// arrived, and the job runs on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_foreground_command_goes_to_the_background_for_a_message() {
    let r = rig(
        vec![
            Scripted::tools(
                "Running it.",
                &[("t1", "proc_run", json!({"argv": ["sleep", "30"]}))],
            ),
            Scripted::text("Heard you."),
        ],
        40,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "run it");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let sent = Instant::now();
    let b = r.submit(&s, "how is it going");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "{:?}",
        sent.elapsed()
    );
    assert_eq!(a.turn_id, b.turn_id);
    let (status, text, meta) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Background, "{text}");
    assert!(text.contains("a message arrived"), "{text}");
    assert_eq!(meta["interrupted_by"], "message");
    assert_eq!(meta["job"], "j1");
    assert!(r.request(1).contains("how is it going"));
}

/// A batch's step waits the same way: past `STEER_AFTER` a message sends the
/// running step to the background at once, the result says a message arrived
/// and that the steps after it will not run, and the message joins the turn
/// (a planted revert of the batch's yield was missed before this test).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_step_goes_to_the_background_for_a_message() {
    let r = rig(
        vec![
            Scripted::tools(
                "Running the steps.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"steps": [{"argv": ["true"]}, {"argv": ["sleep", "30"]}, {"argv": ["true"]}]}),
                )],
            ),
            Scripted::text("Heard you."),
        ],
        40,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "run the steps");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let sent = Instant::now();
    let b = r.submit(&s, "how far along");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "{:?}",
        sent.elapsed()
    );
    assert_eq!(a.turn_id, b.turn_id, "the message joined the running turn");
    let (status, text, meta) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Background, "{text}");
    assert!(text.contains("because a message arrived"), "{text}");
    assert_eq!(meta["interrupted_by"], "message");
    assert!(r.request(1).contains("how far along"));
}

/// A wake that comes due while the turn waits ends the wait, and the turn reads it at its next step: on 2026-12-31 one waited
/// 3 h 40 for the end of its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_that_comes_due_ends_the_wait_and_is_read_in_the_turn() {
    let r = rig(
        vec![
            Scripted::tools("Waiting.", &[("t1", "time_wait", json!({"secs": 60}))]),
            Scripted::text("Read it."),
        ],
        40,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "wait a minute");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let s: SessionRecord = r.core.store.get_session(&s.session_id).unwrap().unwrap();
    let exec = s.execution_id.unwrap();
    let wake = theseus_kernel::NewWake {
        due_at_ms: r.core.kernel.now_ms(),
        note: "look at the tide".into(),
        ..Default::default()
    };
    r.core
        .kernel
        .create_wake(&exec, None, wake, "test")
        .unwrap();
    let t0 = Instant::now();
    crate::harness::tell_running(&r.core);
    a.await.unwrap();
    assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    assert!(r.request(1).contains("look at the tide"));
    let (_, text, _) = r.result(&s.session_id, "t1");
    assert!(text.contains("so the wait returned early"), "{text}");
}

/// A wake, a continuation or a task's turn queued behind a running turn is
/// no person's message: it raises no signal and offers itself to no turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_persons_input_is_offered_to_the_running_turn() {
    let r = rig(vec![], 10, 0, |_| {});
    let s = r.session();
    let turning = r.core.tools.job_waits.steers.open(&s.session_id, "exe_a");
    let req = request(&r.core, &s, "a message");
    let now = Instant::now();
    for class in [Class::Wake, Class::Task] {
        assert!(
            r.core.runner.steered(&req, class, now).await.is_none(),
            "{class:?}"
        );
    }
    let mut no_input = request(&r.core, &s, "x");
    no_input.input = None;
    assert!(r
        .core
        .runner
        .steered(&no_input, Class::Person, now)
        .await
        .is_none());
    let mut prompt = request(&r.core, &s, "x");
    prompt.prompt = Some(crate::mcp::prompts::PromptInput {
        author: "prompt:srv/p".into(),
        messages: vec![],
    });
    assert!(r
        .core
        .runner
        .steered(&prompt, Class::Person, now)
        .await
        .is_none());
    assert!(!r.core.tools.job_waits.steers.any(), "nothing was offered");
    drop(turning);
}

/// A message's node and the `turn.steered` row are one frame, so a crash
/// leaves it written once or not at all. A frame that fails is the case: the
/// turn faults, nothing of the message is written, and the message queues
/// and runs as its own turn: delivered once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_frame_that_fails_leaves_the_message_to_run_once_as_a_turn() {
    let r = rig(
        vec![
            Scripted::tools(
                "Starting.",
                &[("t1", "proc_run", background(&["sleep", "30"]))],
            ),
            Scripted::tools(
                "Waiting.",
                &[("t2", "job_wait", json!({"job": "j1", "timeout_secs": 60}))],
            ),
            Scripted::text("never read"),
            Scripted::text("Answering you."),
        ],
        10,
        0,
        |_| {},
    );
    let frames: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let seen = frames.clone();
    r.core.store.fail_turn_frame(move |records| {
        let kinds: Vec<String> = records
            .iter()
            .map(|rec| match rec.kind {
                theseus_store::kinds::LEDGER => serde_json::from_slice::<Value>(&rec.payload)
                    .map(|v| v["kind"].as_str().unwrap_or("?").to_string())
                    .unwrap_or_default(),
                theseus_store::kinds::NODE => format!(
                    "node:{}",
                    String::from_utf8_lossy(&rec.payload).contains("cancel it")
                ),
                _ => String::new(),
            })
            .collect();
        let steering = kinds.iter().any(|k| k == "turn.steered");
        seen.lock().unwrap().push(kinds);
        steering
    });
    let s = r.session();
    let a = r.submit(&s, "build it");
    r.until_calls(2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let b = r.submit(&s, "cancel it");
    let _ = a.await;
    let _ = b.await.unwrap();
    // The one frame that held the steer row held the message's node, and
    // failed: no row of it was written, and the message was written once.
    let seen = frames.lock().unwrap();
    let steering: Vec<&Vec<String>> = seen
        .iter()
        .filter(|f| f.iter().any(|k| k == "turn.steered"))
        .collect();
    assert_eq!(steering.len(), 1, "{seen:?}");
    assert!(steering[0].iter().any(|k| k == "node:true"), "{steering:?}");
    assert!(r.rows("turn.steered").is_empty(), "the frame failed");
    assert_eq!(
        r.said(&s.session_id)
            .iter()
            .filter(|t| *t == "cancel it")
            .count(),
        1,
        "delivered once"
    );
}

/// `time.wait` is ended at once by a person's message, as a `job.wait` is: the wait returns saying how long it
/// waited and that a message arrived, the message is in the very next request, the turn is the same one (issue 72).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_during_time_wait_returns_the_wait_early() {
    let r = rig(
        vec![
            Scripted::tools(
                "Waiting.",
                &[(
                    "t1",
                    "time_wait",
                    json!({"secs": 60, "why": "the deploy to settle"}),
                )],
            ),
            Scripted::text("Not waiting."),
        ],
        10,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit(&s, "wait for the deploy");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let sent = Instant::now();
    let b = r.submit(&s, "never mind");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "answered {:?} after the message, not at the wait's end",
        sent.elapsed()
    );
    let sid = &s.session_id;
    let (status, text, meta) = r.result(sid, "t1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("of 60: something new came in, so the wait returned early"),
        "{text}"
    );
    assert_eq!(meta["interrupted_by"], "message");
    assert!(meta["waited_ms"].as_u64().unwrap() < 5_000, "{meta}");
    let next = r.request(1);
    let (wait, msg) = (next.find("something new came in"), next.find("never mind"));
    assert!(wait.is_some() && msg > wait, "{next}");
    assert_eq!(a.turn_id, b.turn_id, "the running turn answered both");
    assert_eq!(r.fake.requests().len(), 2, "no turn of its own");
}

/// A wait that nothing interrupts waits as long as it was asked and says so; one asked for more than the longest
/// wait is cut to it and says that; a bad call is the model's mistake, in words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn time_wait_waits_its_time_and_is_cut_at_the_longest_wait() {
    let r = rig(
        vec![
            Scripted::tools("One.", &[("t1", "time_wait", json!({"secs": 1}))]),
            Scripted::tools("Two.", &[("t2", "time_wait", json!({"secs": 5000}))]),
            Scripted::tools("Three.", &[("t3", "time_wait", json!({"secs": 0}))]),
            Scripted::text("Done."),
        ],
        1,
        0,
        |c| c.tools.job_wait_max_secs = 2,
    );
    let s = r.session();
    let t0 = Instant::now();
    r.submit(&s, "wait a little").await.unwrap();
    let took = t0.elapsed();
    let sid = &s.session_id;
    let (status, text, meta) = r.result(sid, "t1");
    assert_eq!(
        (status, text.as_str()),
        (ResultStatus::Ok, "Waited 1 s."),
        "{text}"
    );
    assert!(meta.get("interrupted_by").is_none(), "{meta}");
    let (status, text, meta) = r.result(sid, "t2");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(
        text,
        "Waited 2 s (the longest one wait lasts; 5000 s was asked)."
    );
    assert_eq!(
        (meta["secs"].as_u64(), meta["asked"].as_u64()),
        (Some(2), Some(5000))
    );
    let (status, text, _) = r.result(sid, "t3");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        took >= Duration::from_secs(3) && took < Duration::from_secs(20),
        "{took:?}"
    );
}

/// The words of issue 84's note, as the model reads them.
const MIDTURN_NOTE: &str = "A message arrived while you worked. Answer it now in one or two lines";

/// Issue 84: the owner's message arrives while the turn waits on a long job. The wait returns, the message is in the
/// next request, and so is the note that asks for the answer now; the job runs on, and the same turn answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_owner_message_during_a_wait_gets_the_note_at_the_next_step() {
    let r = rig(
        vec![
            Scripted::tools(
                "Starting it.",
                &[("t1", "proc_run", background(&["sleep", "4"]))],
            ),
            Scripted::tools(
                "Waiting.",
                &[("t2", "job_wait", json!({"job": "j1", "timeout_secs": 60}))],
            ),
            Scripted::text("Still building; about ten minutes."),
        ],
        10,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit_owner(&s, "build it and wait");
    r.until_calls(2).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let b = r.submit_owner(&s, "how long?");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert_eq!(a.turn_id, b.turn_id, "the running turn answered");
    let next = r.request(2);
    let (msg, note) = (next.find("how long?"), next.find(MIDTURN_NOTE));
    assert!(
        msg.is_some() && note > msg,
        "the note follows the message: {next}"
    );
    assert_eq!(next.matches(MIDTURN_NOTE).count(), 1, "{next}");
    assert!(next.contains("then continue."), "the note is whole: {next}");
    // The note ends nothing: the same turn, no extra call, the job still runs.
    assert_eq!(r.fake.requests().len(), 3);
    assert_eq!(
        a.output.matches("about ten minutes").count(),
        1,
        "{}",
        a.output
    );
    let sid = &s.session_id;
    let job = r
        .core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool_use_id,
                correlation_id,
                ..
            } if tool_use_id == "t1" => correlation_id,
            _ => None,
        })
        .expect("the job's call");
    let action = r.core.kernel.action(&job).unwrap().unwrap();
    assert_eq!(action.state, theseus_kernel::ActionState::Dispatched);
    assert_eq!(r.rows("turn.steered").len(), 1);
}

/// The note is sent once for one message: a turn that goes back to waiting after it reads no second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_note_is_sent_once_for_one_message() {
    let r = rig(
        vec![
            Scripted::tools("Waiting.", &[("t1", "time_wait", json!({"secs": 60}))]),
            Scripted::tools("Waiting again.", &[("t2", "time_wait", json!({"secs": 1}))]),
            Scripted::text("Done."),
        ],
        10,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit_owner(&s, "wait for the deploy");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let b = r.submit_owner(&s, "any news?");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert_eq!(a.turn_id, b.turn_id);
    assert_eq!(r.fake.requests().len(), 3);
    assert_eq!(r.request(1).matches(MIDTURN_NOTE).count(), 1);
    assert_eq!(
        r.request(2).matches(MIDTURN_NOTE).count(),
        1,
        "the third request still holds the one note, not a second"
    );
    let notes = r
        .core
        .store
        .session_nodes(&s.session_id)
        .unwrap()
        .into_iter()
        .filter(|(_, n)| matches!(&n.body, Body::UserMessage { text, .. } if text.contains(MIDTURN_NOTE)))
        .count();
    assert_eq!(notes, 1, "one note node for one message");
}

/// A message that arrived while a model call ran, whose words were written after it: that model had not read it, so its
/// words are no answer, and the note goes in (build 314).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_of_a_call_that_ran_when_the_message_came_do_not_spare_the_note() {
    let r = rig(
        vec![
            Scripted::tools("On it.", &[("t1", "time_wait", json!({"secs": 1}))]),
            Scripted::text("Done."),
        ],
        10,
        600,
        |_| {},
    );
    let s = r.session();
    let a = r.submit_owner(&s, "start the deploy");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let b = r.submit_owner(&s, "and tell me when");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert_eq!(a.turn_id, b.turn_id, "the message joined the turn");
    let next = r.request(1);
    assert!(next.contains("and tell me when"), "{next}");
    assert!(next.contains(MIDTURN_NOTE), "{next}");
}

/// Only the owner's message gets the note: another person's joins the turn and adds none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_from_anyone_but_the_owner_gets_no_note() {
    let r = rig(
        vec![
            Scripted::tools("Waiting.", &[("t1", "time_wait", json!({"secs": 60}))]),
            Scripted::text("Done."),
        ],
        10,
        0,
        |_| {},
    );
    let s = r.session();
    let a = r.submit_owner(&s, "wait for the deploy");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let b = r.submit(&s, "is it done?");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert_eq!(a.turn_id, b.turn_id, "the message joined the turn");
    let next = r.request(1);
    assert!(next.contains("is it done?"), "{next}");
    assert!(!next.contains(MIDTURN_NOTE), "no note: {next}");
}

/// A harmless build command: a shell function stands in for `cargo`, so the call is a real
/// `cargo build` by its command word and runs nothing but an echo.
const CARGO_BUILD_STUB: &str = "cargo() { echo cargo build ok; }; cargo build";
const CARGO_TEST_STUB: &str = "cargo() { echo cargo test ok; }; cargo test";

/// A build the model starts while the machine is short of memory waits for it, and starts when the pressure is
/// gone, with the wait in the job's notice (issue 84, line 2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_waits_for_memory_and_says_so_in_its_notice() {
    let r = rig(
        vec![
            Scripted::tools(
                "Building.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"argv": ["bash", "-c", CARGO_BUILD_STUB]}),
                )],
            ),
            Scripted::text("Built."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(60.0),
        Duration::from_millis(20),
        Duration::from_secs(30),
    );
    let s = r.session();
    let a = r.submit_owner(&s, "build it");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(r.fake.requests().len(), 1, "the build has not started");
    assert!(!a.is_finished(), "the call waits for memory");
    r.core.tools.build_hold.force(Some(1.0));
    a.await.unwrap();
    let (status, text, _) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("waited") && text.contains("for memory"),
        "{text}"
    );
    assert!(
        text.contains("60.0%") && text.contains("cargo build ok"),
        "{text}"
    );
}

/// A build that is still held at the bound is not started, and the result says why; a command that is no build is
/// never held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_is_not_started_onto_a_machine_that_stays_short_of_memory() {
    let r = rig(
        vec![
            Scripted::tools(
                "Building.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"argv": ["bash", "-c", CARGO_TEST_STUB]}),
                )],
            ),
            Scripted::tools(
                "Listing.",
                &[("t2", "proc_run", json!({"argv": ["echo", "plain"]}))],
            ),
            Scripted::text("Done."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(70.0),
        Duration::from_millis(10),
        Duration::from_millis(200),
    );
    let s = r.session();
    r.submit_owner(&s, "test it").await.unwrap();
    let (status, text, _) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("still short of memory") && !text.contains("cargo test ok"),
        "{text}"
    );
    let (status, text, _) = r.result(&s.session_id, "t2");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(text.contains("plain") && !text.contains("waited"), "{text}");
}

/// A message that arrives while a build waits for memory ends the wait: the call is not started, the message and the
/// note come next, and the turn answers it (issue 84, both lines).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_ends_a_build_s_wait_for_memory_and_is_answered() {
    let r = rig(
        vec![
            Scripted::tools(
                "Building.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"argv": ["bash", "-c", CARGO_BUILD_STUB]}),
                )],
            ),
            Scripted::text("Waiting on memory; the build starts when it frees."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(60.0),
        Duration::from_millis(20),
        Duration::from_secs(120),
    );
    let s = r.session();
    let a = r.submit_owner(&s, "build it");
    r.until_calls(1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let sent = Instant::now();
    let b = r.submit_owner(&s, "what is happening?");
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert!(
        sent.elapsed() < Duration::from_secs(10),
        "{:?}",
        sent.elapsed()
    );
    assert_eq!(a.turn_id, b.turn_id);
    let (status, text, _) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("a message arrived") && !text.contains("cargo build ok"),
        "{text}"
    );
    let next = r.request(1);
    assert!(
        next.find("what is happening?") < next.find(MIDTURN_NOTE),
        "{next}"
    );
    assert!(next.contains(MIDTURN_NOTE), "{next}");
}

/// A later step the hold refuses keeps the steps before it: their output and status stay in the answer, and the
/// step and the ones after it are named as not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_later_step_keeps_the_steps_before_it() {
    let r = rig(
        vec![
            Scripted::tools(
                "Two steps.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"steps": [
                        {"argv": ["echo", "first-step-output"]},
                        {"argv": ["bash", "-c", CARGO_BUILD_STUB]},
                        {"argv": ["echo", "third"]},
                    ]}),
                )],
            ),
            Scripted::text("Done."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(70.0),
        Duration::from_millis(10),
        Duration::from_millis(150),
    );
    let s = r.session();
    r.submit_owner(&s, "run both").await.unwrap();
    let (status, text, meta) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("first-step-output"), "{text}");
    assert!(text.contains("exit code 0"), "{text}");
    assert!(text.contains("still short of memory"), "{text}");
    assert!(text.contains("did not run"), "{text}");
    assert!(
        text.contains("step 3 of 3") && text.contains("not run"),
        "{text}"
    );
    assert!(!text.contains("Nothing ran"), "{text}");
    // The result's own meta carries the step rows: the first ran and exited 0, the held step and
    // the one after it did not run.
    let steps = meta["steps"].as_array().expect("step rows in the meta");
    assert_eq!(steps.len(), 3, "{meta}");
    assert_eq!(
        (steps[0]["ran"].clone(), steps[0]["exit_code"].clone()),
        (json!(true), json!(0))
    );
    assert_eq!(steps[1]["ran"], json!(false), "{meta}");
    assert_eq!(steps[2]["ran"], json!(false), "{meta}");
}

/// A memory hold is no run of a step: a hold longer than the batch's synchronous wait does not send the step it
/// held to the background the moment it starts, nor skip the steps after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_longer_than_the_batch_wait_does_not_background_the_steps() {
    let r = rig(
        vec![
            Scripted::tools(
                "Three steps.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"steps": [
                        {"argv": ["bash", "-c", CARGO_BUILD_STUB]},
                        {"argv": ["echo", "second-step-output"]},
                        {"argv": ["echo", "third-step-output"]},
                    ]}),
                )],
            ),
            Scripted::text("Done."),
        ],
        1,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(60.0),
        Duration::from_millis(20),
        Duration::from_secs(30),
    );
    let s = r.session();
    let a = r.submit_owner(&s, "run all three");
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert_eq!(r.fake.requests().len(), 1, "the first step is still held");
    r.core.tools.build_hold.force(Some(1.0));
    a.await.unwrap();
    let (status, text, _) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("cargo build ok")
            && text.contains("second-step-output")
            && text.contains("third-step-output"),
        "{text}"
    );
    assert!(
        !text.contains("Still running") && !text.contains("not run"),
        "{text}"
    );
}

/// A stop that reaches a later step while it waits for memory keeps the steps before it: their output and status
/// stay in the answer, and only that step and the ones after it are the unstarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_during_a_later_steps_hold_keeps_the_steps_before_it() {
    let r = rig(
        vec![
            Scripted::tools(
                "Three steps.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"steps": [
                        {"argv": ["echo", "first-step-output"]},
                        {"argv": ["bash", "-c", CARGO_BUILD_STUB]},
                        {"argv": ["echo", "third-step-output"]},
                    ]}),
                )],
            ),
            Scripted::text("Done."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(70.0),
        Duration::from_millis(10),
        Duration::from_secs(120),
    );
    let s = r.session();
    let a = r.submit_owner(&s, "run all three");
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let job = r
        .core
        .kernel
        .actions()
        .unwrap()
        .into_iter()
        .find(|a| a.tool == "proc.run")
        .expect("the batch's action");
    r.core
        .stop_execution(&job.execution_id, "test")
        .await
        .unwrap();
    let res = tokio::time::timeout(Duration::from_secs(20), a)
        .await
        .expect("the turn ended")
        .unwrap();
    assert_eq!(res.stop_reason, "stopped");
    let (status, text, meta) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Cancelled, "{text}");
    assert!(
        text.contains("first-step-output") && text.contains("exit code 0"),
        "{text}"
    );
    assert!(
        text.contains("step 2 of 3") && text.contains("Not run"),
        "{text}"
    );
    assert!(
        text.contains("step 3 of 3") && text.contains("not run"),
        "{text}"
    );
    // The headers quote each step's command, so look at output lines only: neither later step printed anything.
    assert!(
        !text
            .lines()
            .any(|l| l == "cargo build ok" || l == "third-step-output"),
        "{text}"
    );
    assert_eq!(meta["stopped_by"], "test", "{meta}");
    let steps = meta["steps"].as_array().expect("step rows in the meta");
    assert_eq!(steps.len(), 3, "{meta}");
    assert_eq!(
        (steps[0]["ran"].clone(), steps[0]["exit_code"].clone()),
        (json!(true), json!(0))
    );
    assert_eq!(
        (steps[1]["ran"].clone(), steps[2]["ran"].clone()),
        (json!(false), json!(false))
    );
}

/// The one exception to `background: true` answering at once: a build or a test run first waits, in the call, while
/// the machine is short of memory (a build is never started onto a machine out of memory, and no job exists yet to
/// hand a handle for). Documented in `toolrun/build_hold.rs`, not in the tool's description (it rides in every request).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_build_waits_for_memory_before_it_answers_with_its_handle() {
    let r = rig(
        vec![
            Scripted::tools(
                "Building.",
                &[(
                    "t1",
                    "proc_run",
                    json!({"argv": ["bash", "-c", CARGO_BUILD_STUB], "background": true}),
                )],
            ),
            Scripted::text("Started."),
        ],
        10,
        0,
        |_| {},
    );
    r.core.tools.build_hold.set(
        Some(60.0),
        Duration::from_millis(20),
        Duration::from_secs(30),
    );
    let s = r.session();
    let a = r.submit_owner(&s, "build it in the background");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        r.fake.requests().len(),
        1,
        "no handle while the build waits for memory"
    );
    assert!(!a.is_finished());
    r.core.tools.build_hold.force(Some(1.0));
    a.await.unwrap();
    let (status, text, _) = r.result(&s.session_id, "t1");
    assert_eq!(status, ResultStatus::Background, "{text}");
}

/// The call's deadline counts from its dispatch, the hold's wait after it: a build's deadline grows by the longest
/// wait, a command that is no build's does not, and a batch counts each build step.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_builds_deadline_covers_its_wait_for_memory() {
    let r = rig(vec![], 10, 0, |_| {});
    let tool = r.core.tools.registry.get("proc.run").unwrap().clone();
    let wait = crate::toolrun::build_hold::WAIT.as_secs();
    let plain = r
        .core
        .tools
        .deadline_ms(tool.as_ref(), &json!({"argv": ["true"], "timeout_secs": 7}));
    let build = r.core.tools.deadline_ms(
        tool.as_ref(),
        &json!({"argv": ["cargo", "test"], "timeout_secs": 7}),
    );
    let line = r.core.tools.deadline_ms(
        tool.as_ref(),
        &json!({"command": "cd x && cargo build", "timeout_secs": 7}),
    );
    let batch = r.core.tools.deadline_ms(
        tool.as_ref(),
        &json!({"timeout_secs": 7, "steps": [{"argv": ["cargo", "check"]}, {"argv": ["echo"]}, {"argv": ["bash", "scripts/gate.sh"]}]}),
    );
    assert_eq!(plain, (7 + 30) * 1000);
    assert_eq!(build, (7 + 30 + wait) * 1000);
    assert_eq!(line, (7 + 30 + wait) * 1000);
    assert_eq!(batch, (21 + 30 + 2 * wait) * 1000);
}
