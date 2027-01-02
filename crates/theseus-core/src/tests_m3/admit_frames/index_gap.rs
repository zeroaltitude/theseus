//! An index write that fails after the log has saved the record (issue 7): a turn of four frames, each in its turn the
//! one the index refuses, the person who sends the message again and goes on in the same conversation, and a restart.
//! Nothing is lost, and no message is asked of the model or run as a call more often than it was sent. What the ledger
//! and the history show is printed (`--no-capture`): it is what the issue records.

use super::*;
use std::time::Duration;

const ASKED: &str = "What does hello.txt say?";

/// The driver as the daemon runs it, ended with the life.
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
        std::fs::write(root.join("hello.txt"), "hi\n").unwrap();
        let store = Store::open(&dir.join("store")).unwrap();
        let fake = Arc::new(FakeProvider::scripted(script));
        let parts = crate::rpc::Parts::for_tests(config(&root, dir), fake.clone(), store);
        let core = Core::build(parts).unwrap();
        let driver = tokio::spawn(crate::harness::drive(core.clone()));
        Self { core, fake, driver }
    }

    async fn end(self) {
        self.driver.abort();
        let _ = self.driver.await;
    }

    /// A message, as a person sends it: what it was answered, or the error he reads.
    async fn say(&self, sid: &str, input: &str) -> Result<String, String> {
        let (live, _) = self.core.live_profile();
        let ran = self.core.runner.run(TurnRequest {
            prompt: None,
            session: self.core.store.get_session(sid).unwrap().unwrap(),
            input: Some(input.into()),
            target: self
                .core
                .runner
                .resolve_target(&live, None, None, None)
                .unwrap(),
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

    /// The `n`th turn frame from now on (the first is 0) is saved by the log and refused by the index.
    fn refuse_frame(&self, n: usize) {
        let (inner, seen) = (
            self.core.store.inner().clone(),
            std::sync::atomic::AtomicUsize::new(0),
        );
        self.core.store.fail_turn_frame(move |_| {
            if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == n {
                inner.fail_next_index_writes(3);
            }
            false
        });
    }

    /// The position of the ledger's last row.
    fn last(&self) -> u64 {
        let rows = self.core.store.ledger_tail::<crate::ledger::LedgerRow>(1);
        rows.unwrap().last().map_or(0, |(p, _)| *p)
    }

    /// The ledger's rows of `kind`, from `after` on.
    fn rows(&self, kind: &str, after: u64) -> usize {
        self.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(5000)
            .unwrap()
            .iter()
            .filter(|(p, r)| *p > after && r.kind == kind)
            .count()
    }

    fn history(&self, sid: &str) -> Vec<String> {
        let nodes = self.core.store.session_nodes(sid).unwrap();
        nodes
            .iter()
            .filter_map(|(p, n)| match &n.body {
                Body::UserMessage { text, .. } => Some(format!("{p} he: {text}")),
                Body::AssistantMessage { blocks, .. } => Some(format!(
                    "{p} it: {}",
                    serde_json::to_string(blocks).unwrap()
                )),
                Body::ToolResult { content, .. } => Some(format!("{p} result: {content}")),
                _ => None,
            })
            .collect()
    }

    fn show(&self, when: &str, sid: &str, after: u64) {
        let counts: Vec<String> = [
            "execution.running",
            "turn.started",
            "turn.ended",
            "turn.failed",
            "action.dispatched",
        ]
        .iter()
        .map(|k| format!("{k} {}", self.rows(k, after)))
        .collect();
        println!("  {when}: {}", counts.join(", "));
        println!("    requests to the model {}", self.fake.requests().len());
        for e in self.core.kernel.executions().unwrap() {
            println!("    execution {:?}, turns {}", e.state, e.turns);
        }
        for h in self.history(sid) {
            println!("    {h}");
        }
    }
}

/// How often `line` ends one of `history`'s.
fn times(history: &[String], line: &str) -> usize {
    history.iter().filter(|h| h.ends_with(line)).count()
}

async fn a_refused_frame(n: usize) {
    println!("== the index refuses frame {n}");
    let dir = tempfile::tempdir().unwrap();
    let reads = || {
        Scripted::tools(
            "Reading.",
            &[("t1", "fs_read", json!({"path": "hello.txt"}))],
        )
    };
    let life = Life::on(
        dir.path(),
        vec![
            Scripted::text("Hello."),
            reads(),
            Scripted::text("It says hi."),
            Scripted::text("Answer three."),
            Scripted::text("Answer four."),
            Scripted::text("Answer five."),
            Scripted::text("Answer six."),
        ],
    );
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    let sid = rec.session_id.clone();
    life.core.store.put_session(&sid, &rec).unwrap();
    life.say(&sid, "Good morning").await.unwrap();
    let after = life.last();
    life.refuse_frame(n);
    let first = life.say(&sid, ASKED).await;
    println!("  first: {first:?}");
    assert!(life.core.store.inner().ledger_gap().is_some(), "no gap");
    // What the driver does by itself with what the failed turn left: past its first waits (2 and 4 s).
    tokio::time::sleep(Duration::from_secs(7)).await;
    life.show("before he goes on", &sid, after);
    println!("  again: {:?}", life.say(&sid, ASKED).await);
    println!("  next: {:?}", life.say(&sid, "And thank you").await);
    life.show("before the restart", &sid, after);
    let sent = life.fake.requests().len();
    let last = life.last();
    life.end().await;

    let life = Life::on(
        dir.path(),
        vec![Scripted::text("After."), Scripted::text("After two.")],
    );
    assert!(life.core.store.inner().ledger_gap().is_none(), "healed");
    tokio::time::sleep(Duration::from_secs(3)).await;
    life.show("after the restart", &sid, after);
    let history = life.history(&sid);
    let asked = times(&history, ASKED);
    println!(
        "  the message stands {asked} times; {sent} requests in the first life; log to {last}"
    );
    assert!((1..=2).contains(&asked), "{history:#?}");
    let verified = life
        .core
        .ledger_verify(serde_json::Value::Null)
        .await
        .unwrap();
    println!(
        "  ledger verify: ok {}, {} rows",
        verified.ok, verified.rows
    );
    assert!(verified.ok);
    println!("  on: {:?}", life.say(&sid, "Are you there?").await);
    let asked_of_it = life.fake.requests().pop().map(|r| {
        serde_json::to_string(&r.messages)
            .unwrap()
            .matches(ASKED)
            .count()
    });
    println!("  the model then reads the message {asked_of_it:?} times");
    life.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_log_keeps_what_the_index_refused_through_every_frame_of_a_turn() {
    for n in 0..4 {
        a_refused_frame(n).await;
    }
}
