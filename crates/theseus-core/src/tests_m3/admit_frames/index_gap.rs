//! An index write that fails after the log has saved the record (issue 7): a turn that runs one command, each of its
//! frames in its turn the one the index refuses, the person who sends the message again and goes on in the same
//! conversation, and a restart. It holds that nothing is lost; what it prints, by frame, is what issue 7 records: how
//! often the message and the "running" row stand, and whether the model was asked, and the command run, once more.
//! By hand: `cargo nextest run -p theseus-core --run-ignored only --no-capture -E 'test(index_gap::)'`.

use super::*;
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const ASKED: &str = "Run it once.";

/// The core and its driver as the daemon runs them, on `dir`'s store.
struct Life {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    driver: tokio::task::JoinHandle<()>,
}

impl Life {
    fn on(dir: &Path, script: Vec<Scripted>) -> Self {
        let root = dir.join("work");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut cfg = config(&root, dir);
        cfg.policy.enforcement = Posture::Notify;
        cfg.policy.tools.remove("proc.run");
        let store = Store::open(&dir.join("store")).unwrap();
        let fake = Arc::new(FakeProvider::scripted(script));
        let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake.clone(), store)).unwrap();
        let c = core.clone();
        let driver = tokio::spawn(async move {
            let drain = async {
                loop {
                    c.drain_spool();
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::join!(crate::harness::drive(c.clone()), drain);
        });
        Self { core, fake, driver }
    }

    async fn end(self) {
        self.driver.abort();
        let _ = self.driver.await;
    }

    /// A message, as a person sends it: what it was answered, or the error he reads.
    async fn say(&self, sid: &str, input: &str) -> Result<String, String> {
        let (live, _) = self.core.live_profile();
        let runner = &self.core.runner;
        let ran = runner.run(TurnRequest {
            prompt: None,
            session: self.core.store.get_session(sid).unwrap().unwrap(),
            input: Some(input.into()),
            target: runner.resolve_target(&live, None, None, None).unwrap(),
            sink: EventSink::new(self.core.bus.clone(), sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        });
        match tokio::time::timeout(Duration::from_secs(20), ran).await {
            Ok(Ok(r)) => Ok(r.output),
            Ok(Err(e)) => Err(format!("{e:#}")),
            Err(_) => Err("no answer in 20 s".into()),
        }
    }

    /// The `n`th turn frame from now on (the first is 0) is saved by the log and refused by the index. What each frame
    /// holds goes to the list this answers.
    fn refuse_frame(&self, n: Option<usize>) -> Arc<std::sync::Mutex<Vec<String>>> {
        let (inner, seen) = (self.core.store.inner().clone(), AtomicUsize::new(0));
        let frames: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let into = frames.clone();
        self.core.store.fail_turn_frame(move |records| {
            if Some(seen.fetch_add(1, Ordering::SeqCst)) == n {
                inner.fail_next_index_writes(3);
            }
            let kinds = records.iter().map(|r| match r.kind {
                theseus_store::kinds::LEDGER => serde_json::from_slice::<Value>(&r.payload)
                    .map(|v| v["kind"].as_str().unwrap_or("?").to_string())
                    .unwrap_or_default(),
                theseus_store::kinds::NODE => "node".into(),
                theseus_store::kinds::EXECUTION => "execution".into(),
                theseus_store::kinds::ACTION => "action".into(),
                _ => "-".into(),
            });
            let kinds: Vec<String> = kinds.filter(|k| k != "-").collect();
            into.lock().unwrap().push(kinds.join(" "));
            false
        });
        frames
    }

    /// The ledger's rows of `kind` after the position `after`.
    fn rows(&self, kind: &str, after: u64) -> usize {
        let rows = self
            .core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(5000);
        let rows = rows.unwrap();
        rows.iter()
            .filter(|(p, r)| *p > after && r.kind == kind)
            .count()
    }

    fn history(&self, sid: &str) -> Vec<String> {
        let nodes = self.core.store.session_nodes(sid).unwrap();
        let line = |n: &crate::node::Node| match &n.body {
            Body::UserMessage { text, .. } => Some(format!("he: {text}")),
            Body::AssistantMessage { blocks, .. } => Some(format!(
                "it: {}",
                blocks
                    .iter()
                    .map(|b| b["text"].as_str().or(b["id"].as_str()).unwrap_or("?"))
                    .collect::<Vec<_>>()
                    .join(" + ")
            )),
            Body::ToolResult {
                tool_use_id,
                content,
                ..
            } => Some(format!("result of {tool_use_id}: {}", content.trim())),
            _ => None,
        };
        nodes.iter().filter_map(|(_, n)| line(n)).collect()
    }

    fn shown(&self, out: &mut String, when: &str, sid: &str, after: u64) {
        let (running, started) = (
            self.rows("execution.running", after),
            self.rows("turn.started", after),
        );
        let (ended, failed) = (
            self.rows("turn.ended", after),
            self.rows("turn.failed", after),
        );
        let requests = self.fake.requests().len();
        let state = self.core.kernel.executions().unwrap();
        let state: Vec<String> = state
            .iter()
            .map(|e| format!("{:?} after {} turns", e.state, e.turns))
            .collect();
        let history = self.history(sid).join(" | ");
        let state = state.join(", ");
        writeln!(out, "  {when}: execution.running {running}, turn.started {started}, ended {ended}, failed {failed}; {requests} requests; {state}\n    {history}").unwrap();
    }

    /// What request `i` is told of the command: nothing, that no result was recorded, or its result.
    fn told_of_it(&self, i: usize) -> Option<&'static str> {
        let r = self.fake.requests().get(i).cloned()?;
        let text = serde_json::to_string(&r.messages).unwrap();
        Some(
            match (text.contains("\"t1\""), text.contains("exit code 0")) {
                (false, _) => "nothing",
                (true, false) => "the call, and that no result was recorded",
                (true, true) => "its result",
            },
        )
    }
}

/// How often the command of the turn ran.
fn ran(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("work/ran.txt")).map_or(0, |t| t.lines().count())
}

fn call(id: &str) -> Scripted {
    let argv = json!({"argv": ["sh", "-c", "echo ran >> ran.txt"]});
    Scripted::tools("Running.", &[(id, "proc_run", argv)])
}

/// One life with frame `n` refused, and the next. `calls_again`: what a model does that is asked as if nothing had been
/// done, it calls once more.
async fn a_refused_frame(n: usize, calls_again: bool) -> String {
    let mut out =
        format!("== the index refuses frame {n}, a second call scripted: {calls_again}\n");
    let dir = tempfile::tempdir().unwrap();
    let mut script = vec![Scripted::text("Hello."), call("t1")];
    if calls_again {
        script.push(call("t2"));
    }
    script.extend(["A.", "B.", "C.", "D.", "E.", "F."].map(Scripted::text));
    let life = Life::on(dir.path(), script);
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    let sid = rec.session_id.clone();
    life.core.store.put_session(&sid, &rec).unwrap();
    life.say(&sid, "Good morning").await.unwrap();
    let rows = life.core.store.ledger_tail::<crate::ledger::LedgerRow>(1);
    let after = rows.unwrap().last().map_or(0, |(p, _)| *p);
    let frames = life.refuse_frame(Some(n));
    let first = life.say(&sid, ASKED).await;
    let frame = frames.lock().unwrap().get(n).cloned();
    writeln!(out, "  the frame: {frame:?}\n  he is told: {first:?}").unwrap();
    // What the driver does by itself with what the turn left: past its first waits (2 and 4 s).
    tokio::time::sleep(Duration::from_secs(7)).await;
    life.shown(&mut out, "by itself", &sid, after);
    let (told, times) = (life.told_of_it(2), ran(dir.path()));
    writeln!(
        out,
        "    the command ran {times} times; the third request is told of it: {told:?}"
    )
    .unwrap();
    for said in [ASKED, "And thank you"] {
        writeln!(out, "  he says {said:?}: {:?}", life.say(&sid, said).await).unwrap();
    }
    life.shown(&mut out, "before the restart", &sid, after);
    let seen = life.history(&sid);
    let gap = life.core.store.inner().ledger_gap().is_some();
    life.end().await;

    let life = Life::on(dir.path(), ["G.", "H.", "I."].map(Scripted::text).into());
    assert!(life.core.store.inner().ledger_gap().is_none(), "healed");
    tokio::time::sleep(Duration::from_secs(3)).await;
    life.shown(&mut out, "after the restart", &sid, after);
    let history = life.history(&sid);
    for line in &seen {
        assert!(history.contains(line), "lost: {line}\n{out}");
    }
    let asked = history.iter().filter(|h| h.ends_with(ASKED)).count();
    assert!(asked >= 1, "the message is lost\n{out}");
    let verified = life.core.ledger_verify(Value::Null).await.unwrap();
    assert!(verified.ok, "the ledger's chain\n{out}");
    let on = life.say(&sid, "Are you there?").await;
    assert!(on.is_ok(), "the conversation goes on: {on:?}\n{out}");
    let last = life.fake.requests().pop().unwrap();
    let last = serde_json::to_string(&last.messages).unwrap();
    let (calls, results) = (
        last.matches("\"tool_use\"").count(),
        last.matches("\"tool_result\"").count(),
    );
    writeln!(out, "  a gap stood: {gap}; the message stands {asked} times; the next request reads it {} times, with {calls} calls and {results} results; the command ran {} times", last.matches(ASKED).count(), ran(dir.path())).unwrap();
    assert_eq!(calls, results, "a call without its result\n{out}");
    life.end().await;
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement with the driver's real waits: by hand (issue 7)"]
async fn nothing_is_lost_whichever_frame_of_a_turn_the_index_refuses() {
    let all = (0..8).flat_map(|n| [(n, false), (n, true)]);
    let runs: Vec<_> = all
        .map(|(n, again)| tokio::spawn(a_refused_frame(n, again)))
        .collect();
    for run in runs {
        println!("{}", run.await.unwrap());
    }
}
