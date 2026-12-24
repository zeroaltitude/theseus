//! A job's handle (theseus-n8gk), through the whole core: `proc.run
//! {background: true}` answers at once with a short id and the job's output
//! path; `job.read` shows its newest lines and the session's running jobs;
//! `job.wait` gives its result inside its window and says it runs past it;
//! a job that ends while its turn runs reaches the model before the next
//! request; another session's job is refused by name; and the gate judges
//! `job.read` as a read and `job.stop` as a run of the job's own program.
//! Jobs run in process (`InlineLauncher`), so none is stopped here (its
//! "wrapper" is this process): `theseusd/tests/job_handles.rs` stops real
//! ones. A task stands in for the daemon's drain, which takes a background
//! job's completion.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, RequestGate, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

struct Rig {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    drain: tokio::task::JoinHandle<()>,
    _dir: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.drain.abort();
    }
}

/// A deployment whose `proc.run` runs with a notice, in process, waiting
/// `sync` seconds, with a drain every 20 ms as the daemon's harness drains
/// on each wrapper's word.
fn rig(script: Vec<Scripted>, sync: u64, edit: impl FnOnce(&mut Config)) -> Rig {
    rig_over(Arc::new(FakeProvider::scripted(script)), sync, edit)
}

/// `rig` over a provider the test built (one that holds a request).
fn rig_over(fake: Arc<FakeProvider>, sync: u64, edit: impl FnOnce(&mut Config)) -> Rig {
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
    edit(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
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

impl Rig {
    async fn turn(&self, session: Option<&str>, input: &str) -> TurnSubmitResult {
        let rec = match session {
            Some(id) => self
                .core
                .store
                .get_session::<SessionRecord>(id)
                .unwrap()
                .unwrap(),
            None => {
                let r = SessionRecord::new(SessionKind::Conversation, None);
                self.core.store.put_session(&r.session_id, &r).unwrap();
                r
            }
        };
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        let sink = EventSink::new(self.core.bus.clone(), &rec.session_id, None);
        self.core
            .runner
            .run(TurnRequest {
                prompt: None,
                surface: None,
                session: rec,
                input: Some(input.into()),
                target,
                sink,
                author: "test".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .unwrap()
    }

    /// The result of call `id` in `session`: its status, text, meta, and
    /// correlation id.
    fn result(&self, session: &str, id: &str) -> (ResultStatus, String, Value, Option<String>) {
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
                    correlation_id,
                    late: false,
                    ..
                } if tool_use_id == id => Some((status, content, meta, correlation_id)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no result for {id}"))
    }

    /// The gate's record of call `id`'s tool-call node.
    fn gate(&self, session: &str, id: &str) -> theseus_protocol::GateRecord {
        self.core
            .store
            .session_nodes(session)
            .unwrap()
            .into_iter()
            .find_map(|(_, n)| match n.body {
                Body::ToolCall {
                    tool_use_id, gate, ..
                } if tool_use_id == id => gate.map(|g| *g),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no call {id}"))
    }

    /// Request `i`'s messages, as JSON text.
    fn request(&self, i: usize) -> String {
        let r = self.fake.requests();
        serde_json::to_string(&r[i].messages).unwrap()
    }
}

/// `background: true` answers at once, before the job's end (the job still
/// runs when the turn has ended, by its action, not a stopwatch, which a
/// loaded machine stretches): its short id, its command and directory, and
/// the file its output goes to; the placeholder's meta names the id, and a
/// session's ids are read again from it (a restart's map).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_run_answers_at_once_with_its_id_and_output_path() {
    let job = json!({"argv": ["sh", "-c", "sleep 30; echo late"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::text("Started."),
        ],
        10,
        |_| {},
    );
    let res = r.turn(None, "start it").await;
    let (status, text, meta, corr) = r.result(&res.session_id, "t1");
    let corr = corr.expect("a job's call has its correlation id");
    let a = r.core.kernel.action(&corr).unwrap().unwrap();
    assert_eq!(
        a.state,
        theseus_kernel::ActionState::Dispatched,
        "it runs on"
    );
    assert_eq!(status, ResultStatus::Background, "{text}");
    assert!(
        text.starts_with("Started job j1 (sh -c sleep 30; echo late) in "),
        "{text}"
    );
    let path = r.core.spool.result_path(&corr);
    assert!(
        text.contains(&format!("; its output goes to {}.\n", path.display())),
        "{text}"
    );
    assert!(
        text.contains(
            "job_read j1 shows its latest output, job_wait j1 waits for it, job_stop j1 stops \
             it. When it ends, you get a notice between your calls."
        ),
        "{text}"
    );
    assert_eq!(meta["job"], "j1");
    let fresh = crate::toolrun::handles::Handles::default();
    let e = fresh
        .resolve(&r.core.store, &res.session_id, "j1")
        .expect("read from the placeholder");
    assert_eq!(e.corr, corr);
}

/// Past its window, a blocking run's answer gains its handle.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_past_its_window_answers_with_its_handle() {
    let r = rig(
        vec![
            Scripted::tools(
                "Running it.",
                &[("t1", "proc_run", json!({"argv": ["sleep", "2"]}))],
            ),
            Scripted::text("It goes on."),
        ],
        1,
        |_| {},
    );
    let res = r.turn(None, "run it").await;
    let (status, text, meta, _) = r.result(&res.session_id, "t1");
    assert_eq!(status, ResultStatus::Background, "{text}");
    assert_eq!(
        text,
        "Still running as job j1 after 1 s (timeout 3600 s). job_read, job_wait or job_stop it; \
         its result also arrives by itself when it ends."
    );
    assert_eq!(meta["job"], "j1");
}

/// `job.read` shows a running job's newest lines, how many it has printed
/// and how long it has run; with no job it lists the session's running
/// jobs. The job runs 30 s, past a loaded machine's turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn job_read_shows_the_newest_lines_and_lists_running_jobs() {
    let job = json!({"argv": ["sh", "-c", "echo one; echo two; echo three; sleep 30"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::tools(
                "A moment.",
                &[("t2", "proc_run", json!({"argv": ["sleep", "0.5"]}))],
            ),
            Scripted::tools(
                "Reading it.",
                &[
                    ("t3", "job_read", json!({"job": "j1", "lines": 2})),
                    ("t4", "job_read", json!({})),
                ],
            ),
            Scripted::text("Read."),
        ],
        10,
        |_| {},
    );
    let res = r.turn(None, "start it and look").await;
    let sid = &res.session_id;
    let (status, text, meta, _) = r.result(sid, "t3");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.starts_with("Job j1 (sh -c echo one; echo two; echo three; sleep 30), running "),
        "{text}"
    );
    assert!(
        text.ends_with("; 3 lines so far; the last 2 lines:\ntwo\nthree"),
        "{text}"
    );
    assert_eq!(
        (meta["lines"].as_u64(), meta["shown"].as_u64()),
        (Some(3), Some(2))
    );
    let (_, list, _, _) = r.result(sid, "t4");
    assert!(
        list.starts_with(
            "This session's 1 job running:\nj1 (sh -c echo one; echo two; echo three; sleep 30) in "
        ),
        "{list}"
    );
}

/// `job.wait` gives a job's result as a blocking `proc.run` would, once it
/// ends inside the wait, and says it still runs when the wait ends first.
/// The late result the job's end still writes then says only that the model
/// has it, and the turn takes no other for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn job_wait_gives_the_result_inside_its_window_and_says_still_running_past_it() {
    let quick =
        json!({"argv": ["sh", "-c", "sleep 0.5; printf 'fini%s\\n' shed"], "background": true});
    let slow = json!({"argv": ["sleep", "30"], "background": true});
    let r = rig(
        vec![
            Scripted::tools(
                "Starting them.",
                &[("t1", "proc_run", quick), ("t2", "proc_run", slow)],
            ),
            Scripted::tools(
                "Waiting.",
                &[
                    ("t3", "job_wait", json!({"job": "j1", "timeout_secs": 8})),
                    ("t4", "job_wait", json!({"job": "j2", "timeout_secs": 1})),
                ],
            ),
            Scripted::text("Done waiting."),
        ],
        10,
        |_| {},
    );
    let t0 = Instant::now();
    let res = r.turn(None, "start and wait").await;
    let sid = &res.session_id;
    let (status, text, meta, _) = r.result(sid, "t3");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let cwd = r.core.tools.ctx.cwd.display();
    assert_eq!(text, format!("[exit code 0 · in {cwd}]\nfinished\n"));
    assert!(meta["delivers"].is_string(), "{meta}");
    let (status, text, _, _) = r.result(sid, "t4");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.starts_with("Still running after 1 s. job_read j2 shows"),
        "{text}"
    );
    assert!(t0.elapsed() >= Duration::from_secs(1), "the wait waited");
    let next = r.request(2);
    assert_eq!(next.matches("finished").count(), 1, "given once: {next}");
    assert!(
        next.contains("Its result was given by your job_wait call already."),
        "{next}"
    );
}

/// Where no notice reaches the drain (a daemon on its heartbeat alone, as one
/// whose notify socket's path is too long), `job.wait` still sees the job's
/// end at its next look: it takes the spooled completion itself, as a turn's
/// look at its own job does, and the late result that follows is the short
/// one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn job_wait_takes_the_end_itself_when_no_drain_comes() {
    let quick =
        json!({"argv": ["sh", "-c", "sleep 0.5; printf 'by%s\\n' itself"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", quick)]),
            Scripted::tools(
                "Waiting.",
                &[("t2", "job_wait", json!({"job": "j1", "timeout_secs": 8}))],
            ),
            Scripted::text("Done waiting."),
        ],
        10,
        |_| {},
    );
    r.drain.abort();
    let res = r.turn(None, "start and wait").await;
    let (status, text, meta, _) = r.result(&res.session_id, "t2");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let cwd = r.core.tools.ctx.cwd.display();
    assert_eq!(text, format!("[exit code 0 · in {cwd}]\nbyitself\n"));
    assert!(meta["delivers"].is_string(), "{meta}");
    let next = r.request(2);
    assert!(
        next.contains("Its result was given by your job_wait call already."),
        "{next}"
    );
}

/// A job that ends while its turn still runs reaches the model at the
/// turn's next loop, before its next request, as the late result a later
/// turn would have read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_that_ends_mid_turn_reaches_the_next_request() {
    let quick =
        json!({"argv": ["sh", "-c", "sleep 0.3; printf 'mid%s\\n' turn"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", quick)]),
            Scripted::tools(
                "Working meanwhile.",
                &[("t2", "proc_run", json!({"argv": ["sleep", "1.5"]}))],
            ),
            Scripted::text("Both done."),
        ],
        10,
        |_| {},
    );
    let res = r.turn(None, "start it and keep working").await;
    assert_eq!(res.loops, 3);
    let next = r.request(2);
    assert!(
        next.contains(
            "[Background result for your earlier proc.run call (t1): status ok, exit code 0]"
        ),
        "the third request: {next}"
    );
    assert!(next.contains("midturn"), "{next}");
    assert!(!r.request(1).contains("midturn"), "not before it ended");
}

/// A job's result that settles while its turn's last model call is in flight
/// is read once, by the turn it wakes: the turn that was ending never read it
/// (its last request is held until the job has ended, by its action and not a
/// stopwatch), and the late result is one node, taken in that turn's last
/// frame, which wakes the execution for the next turn (theseus-l6y: a turn's
/// own results are not queued; this one was not its own).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_result_that_lands_as_its_turn_ends_is_read_once_by_the_next_turn() {
    // The job waits for a file the test makes once the request is held, and
    // prints a word its own command line does not spell.
    let hold = tempfile::tempdir().unwrap();
    let go = hold.path().join("go");
    let script = format!(
        "while [ ! -e {} ]; do sleep 0.02; done; printf 'lan%s\\n' ded",
        go.display()
    );
    let job = json!({"argv": ["sh", "-c", script], "background": true});
    let gate = RequestGate::at(1);
    let fake = Arc::new(FakeProvider {
        script: std::sync::Mutex::new(
            vec![
                Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
                Scripted::text("Working."),
            ]
            .into(),
        ),
        gate: Some(gate.clone()),
        ..Default::default()
    });
    let r = rig_over(fake, 10, |_| {});
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    let landed = async {
        gate.reached().await;
        // The turn's second request is held: the job ends now, and the
        // drain settles it for the execution, which no turn reads yet.
        std::fs::write(&go, "").unwrap();
        loop {
            let (_, _, _, corr) = r.result(&sid, "t1");
            let a = r.core.kernel.action(&corr.unwrap()).unwrap().unwrap();
            if a.state == theseus_kernel::ActionState::Succeeded {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        gate.open();
    };
    let (res, ()) = tokio::join!(r.turn(Some(&sid), "start it"), landed);
    // The turn's own requests never carried the result.
    assert_eq!(r.fake.requests().len(), 2);
    for i in 0..2 {
        assert!(!r.request(i).contains("landed"), "request {i}");
    }
    // It is one late node, and the execution is woken for the turn that reads it.
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    let seen: Vec<bool> = nodes
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult { content, late, .. } if content.contains("landed") => Some(late),
            _ => None,
        })
        .collect();
    assert_eq!(seen, vec![true], "one reading, as a late result");
    let e = r.core.kernel.execution(&res.execution_id.unwrap());
    let e = e.unwrap().unwrap();
    assert_eq!(e.state, theseus_kernel::ExecState::Queued);
    assert!(e.queued_results.is_empty(), "taken by the turn's end");
}

/// A job is its session's: another session naming it by its long id is
/// refused by name, and a short id it never gave names nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_sessions_job_is_refused_by_name() {
    let job = json!({"argv": ["sleep", "1"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::text("Started."),
        ],
        10,
        |_| {},
    );
    let a = r.turn(None, "start it").await;
    let (_, _, _, corr) = r.result(&a.session_id, "t1");
    let corr = corr.unwrap();
    r.fake.script.lock().unwrap().extend([
        Scripted::tools(
            "Looking.",
            &[
                ("u1", "job_read", json!({"job": corr})),
                ("u2", "job_wait", json!({"job": "j1"})),
            ],
        ),
        Scripted::text("Not mine."),
    ]);
    let b = r.turn(None, "look at it").await;
    let (status, text, _, _) = r.result(&b.session_id, "u1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert_eq!(
        text,
        format!(
            "Invalid input: job {corr} is another session's: only the session that started a \
             job reads, waits for, or stops it"
        )
    );
    let (status, text, _, _) = r.result(&b.session_id, "u2");
    // Another session's `j1` is no job of this one's: the wait says so, and
    // waits for nothing.
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(text.starts_with("This session has no job j1"), "{text}");
}

/// The gate's classes: `job.read` is a read, open by the template;
/// `job.stop` is a run of the job's own program, its argv and directory,
/// and here waits for approval, as `[policy.tools]` says (so nothing stops
/// this process's in-process job).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_gate_reads_job_read_as_a_read_and_job_stop_as_the_jobs_run() {
    let job = json!({"argv": ["sleep", "1"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::tools(
                "Stopping it.",
                &[
                    ("t2", "job_read", json!({"job": "j1"})),
                    ("t3", "job_stop", json!({"job": "j1"})),
                ],
            ),
            Scripted::text("Asked."),
        ],
        10,
        |c| {
            c.policy.tools.insert("job.stop".into(), Posture::Approve);
        },
    );
    let res = r.turn(None, "start it and stop it").await;
    let sid = &res.session_id;
    let read = r.gate(sid, "t2");
    assert_eq!(read.result.gate, "allow");
    assert_eq!(read.plan.as_ref().unwrap().argv, None);
    let stop = r.gate(sid, "t3");
    assert_eq!(stop.result.gate, "needs_confirm");
    let plan = stop.plan.expect("planned");
    assert_eq!(
        plan.argv.as_deref(),
        Some(&["sleep".to_string(), "1".to_string()][..])
    );
    assert!(
        plan.summary.starts_with("stop job j1 (`sleep 1`) in "),
        "{}",
        plan.summary
    );
    assert_eq!(plan.resources[0].access, theseus_tools::Access::Exec);
}

/// Esc's stop, `execution.stop {keep_jobs: true}` through the protocol
/// (theseus-wy6v.1), leaves the session's background job running: not told
/// to stop, still dispatched, no cancel on its action (chat-ask's join
/// review: the kernel's keeping had a test and the RPC's flag had none).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_keeping_jobs_leaves_the_background_job_running() {
    let job = json!({"argv": ["sh", "-c", "sleep 30; echo late"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::text("Started."),
        ],
        10,
        |_| {},
    );
    let res = r.turn(None, "start it").await;
    let corr = r
        .result(&res.session_id, "t1")
        .3
        .expect("its correlation id");
    let eid = r
        .core
        .kernel
        .open_executions()
        .unwrap()
        .into_iter()
        .find(|e| e.session_id == res.session_id)
        .expect("the conversation's execution")
        .id;
    let stopped = crate::tests_route::call(
        &r.core,
        "execution.stop",
        json!({"execution_id": eid, "author": "theseus chat", "keep_jobs": true}),
    )
    .await;
    assert!(
        !stopped["stopped_actions"].to_string().contains(&corr),
        "the job was told to stop: {stopped}"
    );
    let a = r.core.kernel.action(&corr).unwrap().unwrap();
    assert_eq!(
        a.state,
        theseus_kernel::ActionState::Dispatched,
        "it runs on"
    );
    assert!(a.cancel.is_none(), "no cancel on the kept job");
}

/// theseus-zntlw: a session whose directory is outside the workspace roots is
/// asked for every call (`proc.run` there waits, as a run outside the roots
/// always does), but `job.read`, `job.wait` and `job.stop` of its own job read
/// no file and start no program: they never ask.
#[tokio::test]
async fn a_sessions_own_job_tools_never_ask_outside_the_roots() {
    let job = json!({"argv": ["sleep", "30"], "background": true});
    let r = rig(
        vec![
            Scripted::tools("Starting it.", &[("t1", "proc_run", job)]),
            Scripted::text("Started."),
            Scripted::tools(
                "Looking.",
                &[
                    ("t2", "job_read", json!({"job": "j1"})),
                    ("t3", "job_wait", json!({"job": "j1", "timeout_secs": 1})),
                    ("t4", "job_stop", json!({"job": "j1"})),
                ],
            ),
            Scripted::text("Looked."),
        ],
        10,
        |_| {},
    );
    let sid = r.turn(None, "start it").await.session_id;
    // The conversation's directory is now outside the roots.
    let outside = tempfile::tempdir().unwrap();
    let mut rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    rec.dir = Some(outside.path().canonicalize().unwrap().display().to_string());
    r.core.store.put_session(&sid, &rec).unwrap();
    r.turn(Some(&sid), "look at it").await;
    for id in ["t2", "t3", "t4"] {
        let g = r.gate(&sid, id);
        assert_eq!(g.result.gate, "allow", "{id}: {g:?}");
    }
    // And they ran: the wait answered, it was not declined.
    let (status, text, _, _) = r.result(&sid, "t3");
    assert_ne!(status, ResultStatus::Declined, "{text}");
}
