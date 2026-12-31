//! No tool call holds the conversation (build 314), through the whole core: each road a call of the daemon's own process
//! takes lets go of it for a message, or after its bound in a conversation, and its result arrives later, once. The
//! owner's own case, a self change whose gate runs for half an hour, is in `rsi/tests_owner_work.rs`; the DM, a restart
//! and a stop are in `theseusd/tests/behind.rs`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_kernel::ActionState;
use theseus_protocol::{SessionKind, TurnSubmitResult};
use theseus_tools::{AsyncRun, Backend, Plan, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput};
use tokio::task::JoinHandle;

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::toolrun::behind::{GIVE_WAY, KEY};
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// A tool that takes `ms` on its road, and counts its runs.
struct Slow {
    name: &'static str,
    backend: Backend,
    ms: u64,
    runs: Arc<AtomicUsize>,
}

impl Slow {
    fn said(ms: u64) -> ToolOutput {
        ToolOutput {
            text: format!("it took {ms} ms"),
            meta: Value::Null,
        }
    }
}

impl Tool for Slow {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "A tool of a test that takes its time."
    }
    fn input_schema(&self) -> Value {
        json!({"type": "object", "properties": {"n": {"type": "integer"}}})
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        self.backend
    }
    fn retry(&self) -> theseus_tools::Retry {
        theseus_tools::Retry::NonRepeatable
    }
    fn plan(&self, _: &Value, _: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan::default())
    }
    fn run(&self, _: &Value, _: &ToolCtx) -> Result<ToolOutput, ToolFailure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.ms));
        Ok(Self::said(self.ms))
    }
    fn run_async(&self, _: &Value, _: &ToolCtx) -> AsyncRun {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let ms = self.ms;
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok((Self::said(ms), None))
        })
    }
}

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    pub(crate) fake: Arc<FakeProvider>,
    pub(crate) runs: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

/// A core with the two slow tools, `slow.wait` (async) and `slow.compute` (on a core), of `ms` each.
pub(crate) fn rig(script: Vec<Scripted>, ms: u64, sync: u64) -> Rig {
    rig_with(script, ms, sync, |_| {})
}

fn rig_with(script: Vec<Scripted>, ms: u64, sync: u64, edit: impl FnOnce(&mut Config)) -> Rig {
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
    cfg.memory.mode = crate::config::MemoryMode::Off;
    edit(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let mut parts = crate::rpc::Parts::for_tests(cfg, fake.clone(), store);
    let runs = Arc::new(AtomicUsize::new(0));
    for (name, backend) in [
        ("slow.wait", Backend::Async),
        ("slow.compute", Backend::Inproc),
    ] {
        parts.toollets.push(Arc::new(Slow {
            name,
            backend,
            ms,
            runs: runs.clone(),
        }));
    }
    let core = Core::build(parts).unwrap();
    Rig {
        core,
        fake,
        runs,
        _dir: dir,
    }
}

/// A call's result node: its status, its words, its meta, and whether it came late.
type Got = (ResultStatus, String, Value, bool);

impl Rig {
    pub(crate) fn session(&self, task: bool) -> String {
        let mut r = SessionRecord::new(SessionKind::Conversation, None);
        if task {
            r.task = Some(crate::session::TaskOf {
                parent_session: "ses_parent".into(),
                parent_execution: "exe_x".into(),
                by: "tool_x".into(),
                target: None,
                arrangement: None,
                check: None,
                notify_done: false,
            });
        }
        self.core.store.put_session(&r.session_id, &r).unwrap();
        r.session_id
    }

    fn submit(&self, sid: &str, input: &str) -> JoinHandle<TurnSubmitResult> {
        self.submit_as(sid, input, false)
    }

    /// A turn with `input`, the owner's own words or not.
    pub(crate) fn submit_as(
        &self,
        sid: &str,
        input: &str,
        owner: bool,
    ) -> JoinHandle<TurnSubmitResult> {
        self.submit_made_of(sid, input, owner, vec![])
    }

    /// `submit_as`, made of the surface's `messages`.
    pub(crate) fn submit_made_of(
        &self,
        sid: &str,
        input: &str,
        owner: bool,
        messages: Vec<String>,
    ) -> JoinHandle<TurnSubmitResult> {
        let core = self.core.clone();
        let session = core
            .store
            .get_session::<SessionRecord>(sid)
            .unwrap()
            .unwrap();
        let (live, _) = core.live_profile();
        let target = core.runner.resolve_target(&live, None, None, None).unwrap();
        let req = TurnRequest {
            prompt: None,
            sink: EventSink::new(core.bus.clone(), sid, None)
                .from_owner(owner)
                .with_messages(messages),
            session,
            input: Some(input.into()),
            target,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        };
        tokio::spawn(async move { core.runner.run(req).await.unwrap() })
    }

    pub(crate) async fn until(&self, what: &str, f: impl Fn() -> bool) {
        let t0 = Instant::now();
        while !f() {
            assert!(t0.elapsed() < Duration::from_secs(40), "no {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn results(&self, sid: &str, id: &str) -> Vec<Got> {
        let nodes = self.core.store.session_nodes(sid).unwrap();
        (nodes.into_iter())
            .filter_map(|(_, n)| match n.body {
                Body::ToolResult {
                    tool_use_id,
                    status,
                    content,
                    meta,
                    late,
                    ..
                } if tool_use_id == id => Some((status, content, meta, late)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn execution(&self, sid: &str) -> theseus_kernel::Execution {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let id = rec.execution_id.unwrap();
        self.core.kernel.execution(&id).unwrap().unwrap()
    }

    /// Until the call behind has settled; then the turn its end asks for, as the driver gives it.
    async fn its_end(&self, sid: &str) {
        self.until("the end", || self.core.tools.behind.count() == 0)
            .await;
        let e = self.execution(sid);
        assert_eq!(e.queued_results.len(), 1, "queued for the execution");
        assert_eq!(
            e.state,
            theseus_kernel::ExecState::Queued,
            "and it is given a turn"
        );
        self.core.continue_execution(&e.id).await.unwrap();
        assert!(self.execution(sid).queued_results.is_empty());
    }
}

/// KEY: each road lets go of its call for a message, in about [`GIVE_WAY`]; the message is answered by the turn that ran;
/// the call has one result in its place and its true one later; and it ran once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_takes_the_turn_back_from_a_call_on_either_road() {
    for tool in ["slow_wait", "slow_compute"] {
        let r = rig(
            vec![
                Scripted::tools("Measuring.", &[("t1", tool, json!({"n": 1}))]),
                Scripted::text("Here I am."),
                Scripted::text("It is measured."),
            ],
            9_000,
            60,
        );
        let sid = r.session(false);
        let first = r.submit(&sid, "measure it");
        r.until("run", || r.runs.load(Ordering::SeqCst) == 1).await;
        let sent = Instant::now();
        let second = r.submit(&sid, "are you there");
        let (first, second) = (first.await.unwrap(), second.await.unwrap());
        let took = sent.elapsed();
        assert!(took < Duration::from_secs(7), "{tool}: {took:?}");
        assert_eq!(first.turn_id, second.turn_id, "{tool}");
        let got = r.results(&sid, "t1");
        assert_eq!(got.len(), 1, "{tool}: one result in its place");
        let (status, text, meta, late) = &got[0];
        assert_eq!(*status, ResultStatus::Background, "{tool}: {text}");
        assert!(text.contains("a message arrived") && !late, "{text}");
        assert_eq!(meta[KEY], "message");
        assert_eq!(r.core.tools.behind.count(), 1, "{tool}: it goes on");
        let asked = serde_json::to_string(&r.fake.requests()[1].messages).unwrap();
        assert!(asked.contains("are you there"), "{asked}");

        r.its_end(&sid).await;
        let got = r.results(&sid, "t1");
        assert_eq!(got.len(), 2, "{tool}: {got:?}");
        assert_eq!(
            (got[1].0, got[1].1.as_str(), got[1].3),
            (ResultStatus::Ok, "it took 9000 ms", true),
            "{tool}"
        );
        assert_eq!(r.runs.load(Ordering::SeqCst), 1, "{tool}: run once");
        let left = r.core.spool.dir().join("results");
        let left = std::fs::read_dir(left).unwrap().count();
        assert_eq!(left, 0, "{tool}: what waited for the turn is gone");
    }
}

/// With no message a call of a conversation goes behind at its bound; a task's stays, since nobody waits on its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_call_leaves_a_conversation_free_by_itself_and_a_task_waits() {
    for (task, status) in [(false, ResultStatus::Background), (true, ResultStatus::Ok)] {
        let r = rig(
            vec![
                Scripted::tools("Measuring.", &[("t1", "slow_wait", json!({}))]),
                Scripted::text("Going on."),
                Scripted::text("Done."),
            ],
            6_000,
            1,
        );
        let sid = r.session(task);
        r.submit(&sid, "measure it").await.unwrap();
        let got = r.results(&sid, "t1");
        assert_eq!((got.len(), got[0].0), (1, status), "task: {task}: {got:?}");
        if !task {
            // `proc_sync_secs`, and never under what a message gives a call.
            assert_eq!(got[0].2[KEY], "long");
            assert!(got[0].1.contains(&format!("{} s", GIVE_WAY.as_secs())));
            r.its_end(&sid).await;
            assert_eq!(r.results(&sid, "t1")[1].0, ResultStatus::Ok);
        }
    }
}

/// The same call made again while the first goes on is not run, and what a response had after it is not started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_goes_on_is_not_run_twice_and_nothing_starts_after_it_as_if_it_had_ended() {
    let r = rig(
        vec![
            Scripted::tools(
                "Measuring, then telling.",
                &[
                    ("t1", "slow_wait", json!({"n": 1})),
                    ("t2", "proc_run", json!({"argv": ["echo", "it is over"]})),
                ],
            ),
            Scripted::tools("Again.", &[("t3", "slow_wait", json!({"n": 1}))]),
            Scripted::text("It still runs."),
            Scripted::text("Done."),
        ],
        8_000,
        60,
    );
    let sid = r.session(false);
    let first = r.submit(&sid, "measure it, then say so");
    r.until("run", || r.runs.load(Ordering::SeqCst) == 1).await;
    let second = r.submit(&sid, "well");
    first.await.unwrap();
    second.await.unwrap();
    let after = &r.results(&sid, "t2")[0];
    assert_eq!(after.0, ResultStatus::Cancelled, "{after:?}");
    assert!(
        after
            .1
            .contains("an earlier call of this response still runs"),
        "{}",
        after.1
    );
    let again = &r.results(&sid, "t3")[0];
    assert_eq!(again.0, ResultStatus::Cancelled, "{again:?}");
    assert!(again.1.contains("the same call still runs"), "{}", again.1);
    r.its_end(&sid).await;
    assert_eq!(r.runs.load(Ordering::SeqCst), 1);
}

/// A stop reaches a call behind after its turn has ended, and the conversation reads that it was stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_ends_a_call_behind_and_says_so_once() {
    let r = rig(
        vec![
            Scripted::tools("Measuring.", &[("t1", "slow_wait", json!({}))]),
            Scripted::text("Here."),
            Scripted::text("It was stopped."),
        ],
        60_000,
        60,
    );
    let sid = r.session(false);
    let first = r.submit(&sid, "measure it");
    r.until("run", || r.runs.load(Ordering::SeqCst) == 1).await;
    r.submit(&sid, "hello").await.unwrap();
    first.await.unwrap();
    let e = r.execution(&sid);
    let stop = r
        .core
        .kernel
        .stop_execution(&e.id, "test")
        .unwrap()
        .unwrap();
    let ended = (r.core.tools)
        .terminate_all(&r.core.kernel, &r.core.store, &stop.to_kill, true)
        .await;
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].action.state, ActionState::Cancelled);
    r.until("the end", || r.core.tools.behind.count() == 0)
        .await;
    r.submit(&sid, "what came of it").await.unwrap();
    let got = r.results(&sid, "t1");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!((got[1].0, got[1].3), (ResultStatus::Cancelled, true));
    assert!(got[1].1.contains("stopped by test"), "{}", got[1].1);
}

/// More calls than run at once: those still waiting for a slot when the message came are not started, so it waits for one
/// round and not for all of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_does_not_wait_for_the_calls_that_had_no_slot_yet() {
    let ids = ["t1", "t2", "t3", "t4", "t5", "t6"];
    let calls: Vec<_> = (ids.iter().enumerate())
        .map(|(n, id)| (*id, "slow_wait", json!({ "n": n })))
        .collect();
    let mut script = vec![
        Scripted::tools("Measuring six.", &calls),
        Scripted::text("Here."),
    ];
    script.extend((0..4).map(|_| Scripted::text("Noted.")));
    let r = rig_with(script, 12_000, 60, |c| c.tools.parallel_reads = 2);
    let sid = r.session(false);
    let first = r.submit(&sid, "measure them");
    r.until("run", || r.runs.load(Ordering::SeqCst) == 2).await;
    let sent = Instant::now();
    r.submit(&sid, "are you there").await.unwrap();
    first.await.unwrap();
    let took = sent.elapsed();
    assert!(took < Duration::from_secs(7), "{took:?}");
    let status = |id: &str| r.results(&sid, id)[0].0;
    let behind = ids.iter().filter(|i| status(i) == ResultStatus::Background);
    let left = ids.iter().filter(|i| status(i) == ResultStatus::Cancelled);
    assert_eq!((behind.count(), left.count()), (2, 4));
    assert_eq!(r.runs.load(Ordering::SeqCst), 2, "and the rest never ran");
}

/// The owner approves a long call: its turn lets go of it, and what the response had after it is not started beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_starts_beside_an_approved_call_that_goes_on() {
    let r = rig_with(
        vec![
            Scripted::tools(
                "Asking first.",
                &[
                    ("t1", "slow_wait", json!({})),
                    ("t2", "proc_run", json!({"argv": ["echo", "it is over"]})),
                ],
            ),
            Scripted::text("It runs."),
            Scripted::text("Done."),
        ],
        6_000,
        1,
        |c| {
            c.policy.tools.insert("slow.wait".into(), Posture::Approve);
        },
    );
    let sid = r.session(false);
    r.submit(&sid, "measure it").await.unwrap();
    let asked = r.core.kernel.pending_confirms().unwrap()[0].clone();
    r.core
        .kernel
        .frame(&[&asked.execution_id], |k| {
            k.bind_confirm(
                &asked.correlation_id,
                "operator",
                asked.proposal.as_ref().unwrap(),
            )?;
            k.wake(&asked.execution_id, "confirmed").map(|_| ())
        })
        .unwrap();
    r.core
        .continue_execution(&asked.execution_id)
        .await
        .unwrap();
    assert_eq!(r.results(&sid, "t1")[0].0, ResultStatus::Background);
    let after = &r.results(&sid, "t2")[0];
    assert_eq!(after.0, ResultStatus::Cancelled, "{after:?}");
    assert!(after
        .1
        .contains("an earlier call of this response still runs"));
    r.its_end(&sid).await;
}

/// A call behind that has ended, and its execution is cancelled before a turn took its result: the transcript gets what it
/// said, once, and nothing is left over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_keeps_what_a_call_behind_had_said() {
    let r = rig(
        vec![
            Scripted::tools("Measuring.", &[("t1", "slow_wait", json!({}))]),
            Scripted::text("Going on."),
        ],
        5_000,
        1,
    );
    let sid = r.session(false);
    r.submit(&sid, "measure it").await.unwrap();
    r.until("the end", || r.core.tools.behind.count() == 0)
        .await;
    let e = r.execution(&sid);
    r.core.kernel.cancel_execution(&e.id, "test").unwrap();
    let answer = || {
        (r.core.tools)
            .answer_after_cancel(&r.core.kernel, &r.core.store, &sid, &e.id)
            .unwrap()
    };
    assert_eq!(answer().len(), 1);
    assert!(answer().is_empty(), "once");
    let got = r.results(&sid, "t1");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(
        (got[1].0, got[1].1.as_str(), got[1].3),
        (ResultStatus::Ok, "it took 5000 ms", true)
    );
    let left = std::fs::read_dir(r.core.spool.dir().join("results")).unwrap();
    assert_eq!(left.count(), 0);
}

/// A call that cannot be cut short is told to stop, its conversation reads that nobody knows, and then it ends: what it
/// said is written there too, whether the conversation goes on or was cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_stopped_call_said_in_the_end_is_not_lost() {
    for cancelled in [true, false] {
        let r = rig(
            vec![
                Scripted::tools("Measuring.", &[("t1", "slow_compute", json!({}))]),
                Scripted::text("Going on."),
                Scripted::text("Nobody knows yet."),
            ],
            9_000,
            1,
        );
        let sid = r.session(false);
        r.submit(&sid, "measure it").await.unwrap();
        let e = r.execution(&sid);
        let kill = match cancelled {
            true => r.core.kernel.cancel_execution(&e.id, "test").unwrap(),
            false => {
                let stop = r.core.kernel.stop_execution(&e.id, "test").unwrap();
                stop.unwrap().to_kill
            }
        };
        (r.core.tools)
            .terminate_all(&r.core.kernel, &r.core.store, &kill, true)
            .await;
        match cancelled {
            true => {
                let (k, s) = (&r.core.kernel, &r.core.store);
                r.core.tools.answer_after_cancel(k, s, &sid, &e.id).unwrap();
            }
            false => {
                r.submit(&sid, "what came of it").await.unwrap();
            }
        }
        let got = r.results(&sid, "t1");
        assert_eq!((got.len(), got[1].0), (2, ResultStatus::Unknown), "{got:?}");
        r.until("its end", || r.results(&sid, "t1").len() == 3)
            .await;
        let last = &r.results(&sid, "t1")[2];
        assert!(last.1.contains("it took 9000 ms") && last.3, "{last:?}");
        assert_eq!(r.core.tools.behind.count(), 0);
        let left = || {
            let dir = r.core.spool.dir().join("results");
            std::fs::read_dir(dir).unwrap().count()
        };
        r.until("nothing left over", || left() == 0).await;
    }
}

/// What a late result copies is an edge from the very node the conversation reads, written with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_result_is_the_node_its_call_made() {
    let r = rig(
        vec![
            Scripted::tools("Measuring.", &[("t1", "slow_wait", json!({}))]),
            Scripted::text("Going on."),
            Scripted::text("Done."),
        ],
        5_000,
        1,
    );
    let sid = r.session(false);
    r.submit(&sid, "measure it").await.unwrap();
    r.until("the end", || r.core.tools.behind.count() == 0)
        .await;
    let e = r.execution(&sid);
    let corr = e.queued_results[0].clone();
    let path = r.core.spool.result_path(&corr);
    let kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    r.core.continue_execution(&e.id).await.unwrap();
    let late: Vec<String> = (r.core.store.session_nodes(&sid).unwrap().into_iter())
        .filter(|(_, n)| matches!(n.body, Body::ToolResult { late: true, .. }))
        .map(|(_, n)| n.id)
        .collect();
    assert_eq!(late, [kept["node"]["id"].as_str().unwrap()]);
}

/// The guard. Every wait between a call's gate and its result, on every road a call of the daemon's own process takes,
/// and what bounds it. A new `.await` on one of these roads is a new way to hold the owner's conversation: let the turn
/// wait for it in `ToolRuntime::outlast` (work that may take long) or `before_a_message` (what must come before a call
/// starts), and enter it here.
const WAITS: &[(&str, &str, usize, &str)] = &[
    (
        "toolrun.rs",
        "admit",
        2,
        "one judgment, 4 s (`judge/task_words.rs`); then the gate",
    ),
    (
        "toolrun.rs",
        "gate",
        2,
        "`before_a_message`; the 0d judgment, 300 ms (`judge/undo.rs`)",
    ),
    ("toolrun.rs", "start", 1, "`execute`"),
    ("toolrun.rs", "execute", 1, "`dispatch_to_backend`"),
    (
        "toolrun.rs",
        "dispatch_to_backend",
        5,
        "the roads of `a_call_takes_one_of_the_known_roads`",
    ),
    ("toolrun/calls.rs", "run_calls", 1, "`run_batch`"),
    (
        "toolrun/calls.rs",
        "run_batch",
        4,
        "each gate, asked `message_first` between two; the groups; the question",
    ),
    (
        "toolrun/calls.rs",
        "group_in_turn",
        1,
        "`run_group`, started only when nothing waits",
    ),
    (
        "toolrun/calls.rs",
        "run_group",
        4,
        "a slot, held by calls that each let go; the group's calls",
    ),
    ("toolrun/calls.rs", "admitted", 1, "`admit`"),
    (
        "toolrun/inproc.rs",
        "run",
        3,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/inproc.rs",
        "waits",
        1,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/inproc.rs",
        "computes",
        2,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/inproc.rs",
        "run_inproc",
        3,
        "`outlast`, and what it came to",
    ),
    (
        "toolrun/inproc.rs",
        "inproc_end",
        4,
        "a cancel's settling, 3 s; an edit's errors, `[lsp] edit_wait_ms`; 300 ms; 1.5 s",
    ),
    (
        "toolrun/behind.rs",
        "end",
        2,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/behind.rs",
        "waited",
        9,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/behind.rs",
        "outlast",
        5,
        "the wait itself: a message, or the bound",
    ),
    (
        "toolrun/behind.rs",
        "run_waited",
        4,
        "`outlast`; a runtime with no core; a cancel's settling, 3 s",
    ),
    (
        "toolrun/behind.rs",
        "let_go",
        3,
        "a task of the daemon's, which no turn waits for",
    ),
    (
        "toolrun/behind.rs",
        "settle_behind",
        1,
        "a task of the daemon's, which no turn waits for",
    ),
    (
        "toolrun/behind.rs",
        "launch",
        1,
        "a task of its own: `run_hands` waits `before_a_message`",
    ),
    (
        "toolrun/hands.rs",
        "run_hands",
        3,
        "`before_a_message`, twice; a runtime with no core",
    ),
    (
        "toolrun/flow_step.rs",
        "flow_step",
        3,
        "a step is a call: its own road; the flow asks `message_first` between two",
    ),
    ("toolrun/flow_step.rs", "run_flow", 1, "its steps"),
    (
        "toolrun/owner_runs.rs",
        "rex_call",
        1,
        "the call's own task: `outlast` waits for it",
    ),
    (
        "toolrun/job.rs",
        "run_job",
        4,
        "`hold`, `launch_noted`, `wait_in_turn`, `run_steps_noted`",
    ),
    (
        "toolrun/job.rs",
        "run_steps_noted",
        2,
        "400 ms (`call_groups/hint.rs`); the steps",
    ),
    (
        "toolrun/job.rs",
        "launch_noted",
        3,
        "`before_a_message`; `stop_if_told`; 400 ms (`call_groups/hint.rs`)",
    ),
    (
        "toolrun/job.rs",
        "wait_in_turn",
        1,
        "gives way to a message after 1 s (`STEER_AFTER`)",
    ),
    (
        "toolrun/job.rs",
        "hold",
        3,
        "gives way to a message at once",
    ),
    (
        "toolrun/job.rs",
        "launch",
        // One is a test's pause before a key's spawn (`inbound::seam`).
        3,
        "`launch_noted` and `run_steps` wait for it `before_a_message`",
    ),
    (
        "toolrun/job.rs",
        "sudo_ready",
        2,
        "`launch_noted` and `run_steps` wait for it `before_a_message`",
    ),
    ("toolrun/job.rs", "stop_if_told", 1, "`stop_launched`"),
    ("toolrun/job.rs", "stop_launched", 1, "a stop's grace"),
    (
        "toolrun/steps.rs",
        "run_steps",
        4,
        "`stop_if_told`; a step gives way as a job does; 2 s for a wrapper's exit",
    ),
    ("toolrun/steps.rs", "hold_step", 1, "`hold`"),
    ("toolrun/reversible.rs", "decided_or_walled", 1, "`decided`"),
    (
        "toolrun/reversible.rs",
        "decided",
        1,
        "the 0d judgment, 300 ms (`judge/undo.rs`)",
    ),
    (
        "toolrun/reversible.rs",
        "judge_reversibility",
        3,
        "the 0d judgment, 300 ms; a group's, 4 s (`judge/call_kind.rs`); the look at a held build folder, 35 s \
         (`own_builds::lowered`)",
    ),
    (
        "toolrun/reversible.rs",
        "undo_check",
        1,
        "300 ms (`judge/undo.rs`)",
    ),
];

/// What waits in the body of each function of `text`, its tests left out.
fn waits_in(text: &str) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    let mut at = String::new();
    for line in text.split("#[cfg(test)]\nmod ").next().unwrap().lines() {
        let l = line.trim_start();
        if l.starts_with("//") {
            continue;
        }
        if let Some(name) = (l.split_once("fn ").filter(|(before, _)| {
            before
                .split_whitespace()
                .all(|w| matches!(w, "pub" | "async" | "const") || w.starts_with("pub("))
        }))
        .map(|(_, rest)| rest)
        {
            at = name
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
        }
        let n = l.matches(".await").count();
        if n > 0 {
            *found.entry(at.clone()).or_default() += n;
        }
    }
    found
}

#[test]
fn every_wait_on_a_calls_road_is_listed_with_what_bounds_it() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<&str> = WAITS.iter().map(|w| w.0).collect();
    files.dedup();
    let mut wrong = Vec::new();
    for file in files {
        let found = waits_in(&std::fs::read_to_string(dir.join(file)).unwrap());
        let listed: BTreeMap<String, usize> = (WAITS.iter())
            .filter(|w| w.0 == file)
            .map(|w| (w.1.to_string(), w.2))
            .collect();
        if found != listed {
            wrong.push(format!(
                "{file}:\n  in the code {found:?}\n  listed      {listed:?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a wait on a tool call's road came or went. The turn waits for a call in `outlast` (or `before_a_message`) and \
         nowhere else; then say in WAITS what bounds it:\n{}",
        wrong.join("\n")
    );
    assert!(WAITS.iter().all(|w| !w.3.is_empty()));
}

/// The roads themselves: the tool runtime sends a call down one of these and no other, and a harness call that says it
/// may take long goes where the turn can let go of it.
#[test]
fn a_call_takes_one_of_the_known_roads() {
    let text = include_str!("toolrun.rs");
    let from = text.find("async fn dispatch_to_backend(").unwrap();
    let body = &text[from..from + text[from..].find("\n    }\n").unwrap()];
    let body: String = body.split_whitespace().collect();
    let mut roads: Vec<&str> = (body.split("self.run_").skip(1))
        .map(|r| r.split('(').next().unwrap())
        .collect();
    roads.sort_unstable();
    assert_eq!(
        roads,
        ["chat_act", "flow", "hands", "harness", "inproc", "job", "waited"],
        "a new road for a call: does the turn wait for it in `outlast`?"
    );
    for (file, road) in [
        ("toolrun/inproc.rs", "run_inproc"),
        ("toolrun/behind.rs", "run_waited"),
    ] {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let from = text.find(&format!("fn {road}(")).unwrap();
        let body = &text[from..from + text[from..].find("\n    }\n").unwrap()];
        assert!(body.contains(".outlast("), "{road} waits in one place");
    }
    // The harness's plain road is no future: what it runs cannot wait (`fn`, not `async fn`).
    assert!(text.contains("\n    fn run_harness("));
    let r = rig(vec![], 1, 60);
    for t in r.core.tools.registry.all() {
        // What a reader of a run with `--no-capture` lists them by.
        eprintln!(
            "ROAD {} {} {}",
            t.name(),
            t.backend().as_str(),
            t.deadline().map_or(120, |d| d.as_secs())
        );
        let long = t.deadline().is_some() && t.backend() == Backend::Harness;
        assert!(
            !long || crate::toolrun::behind::is_waited(t.name()) || crate::flow::is_flow(t.name()),
            "{} says how long it may take, and runs where nothing can let go of it",
            t.name()
        );
    }
}
