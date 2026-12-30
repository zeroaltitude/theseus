//! The inbound point (M5 25a; design §3, "25a"): `classify.v4` about each
//! message a person sends, against the fake Jev. One request per message,
//! its row keyed by its own id and marked on the turn's trace; none for a
//! slash command, a task's first turn, a wake's turn, or a report's turn;
//! and nothing a turn sends or returns changes when Jev is down, slow,
//! rate-limited, or malformed. (`role.v1` rode the same request in shadow
//! until it was retired, issue 44.)

use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, FakeMode, Scripted as Jev};
use theseus_protocol::Span;
use theseus_store::Record;

use crate::ledger::LedgerRow;
use crate::store::Store;
use crate::tests_judge::{board, kinds, off, rig_on, texts, turn};

/// A scope's rows (`judge:classify`), decoded.
fn scoped(store: &Store, scope: &str) -> Vec<(Record, LedgerRow)> {
    store
        .scope_after(scope, 0)
        .unwrap()
        .into_iter()
        .map(|r| {
            let row: LedgerRow = r.decode().unwrap();
            (r, row)
        })
        .collect()
}

/// Wait (on the runtime's timer) until the inbound pack has `n` rows.
async fn until_inbound(store: &Store, n: usize) -> Vec<LedgerRow> {
    let t0 = Instant::now();
    loop {
        let c = scoped(store, "judge:classify");
        if c.len() >= n {
            return c.into_iter().map(|(_, r)| r).collect();
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{} of {n} inbound judgments recorded",
            c.len()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The turn's `judge` marks, from its trace's root.
fn marks(trace: &Option<Span>) -> Vec<Value> {
    trace
        .as_ref()
        .unwrap()
        .children
        .iter()
        .filter(|s| s.name == "judge" && s.kind == "mark")
        .inspect(|s| assert_eq!(s.start_us, s.end_us.unwrap(), "zero-length"))
        .map(|s| s.attrs.clone())
        .collect()
}

/// `loop.v3`, the gate's packs (step 24) and `rerank.v1` (32c) off, so the inbound point's
/// call is the only one; and `route.v1` (25e) off, so this is 25a's pack
/// alone (`tests_route` asks the route pack too).
pub(crate) fn inbound_only(c: &mut crate::Config) {
    // Recall (on by default) brings its own judgments (theseus-is8t).
    c.memory.mode = crate::config::MemoryMode::Off;
    c.judge
        .packs
        .insert(crate::judge::inbound::ROUTE_PACK.into(), off());
    // The split has a request of its own beside the batch: `tests_split` is its own.
    c.judge
        .packs
        .insert(crate::judge::inbound::SPLIT_PACK.into(), off());
    c.judge.packs.insert("loop.v3".into(), off());
    c.judge
        .packs
        .insert(crate::judge::gate::SECURITY_PACK.into(), off());
    // The reversibility layer asks about every tool call (theseus-p5kln),
    // and these tests count the calls Jev is made at the inbound point.
    c.judge
        .packs
        .insert(crate::judge::undo::PACK_NAME.into(), off());
    c.judge
        .packs
        .insert(crate::judge::people::PACK.into(), off());
    c.judge
        .packs
        .insert(crate::judge::people::seen::SEEN_PACK.into(), off());
    c.judge
        .packs
        .insert(crate::judge::rerank::RERANK_PACK.into(), off());
    // content.v3 (theseus-9ymz0) judges every item a session takes in: `judge::tests_content` is its own.
    c.judge
        .packs
        .insert(crate::judge::content::PACK.into(), off());
    // onto.v1 (theseus-xzxqv) rides this batch when it is on; `tests_onto` is its own.
    c.judge
        .packs
        .insert(crate::judge::onto::ONTO_PACK.into(), off());
}

/// Health's pack list under `inbound_only`.
/// Health's lines once the turn's judged point has read the ladder: the
/// three packs the owner put live stand as his adoption, under the
/// config (26a).
const INBOUND_ALONE: [&str; 36] = [
    "loop.v3: off",
    "security.v6: off (by the config; on the ladder: live (owner: decision of 2026-12-12 08:46 (issue 105): concealed reworded and told only at a higher bar, and only with risky at its confirm line, after every concealed notice of the 30 days before was labelled wrong; a new compiled version goes live on landing (docs/development.md)))",
    "classify.v6: live",
    "split.v1: off",
    "route.v24: off (by the config; on the ladder: live (owner: decision of 2026-12-21 20:30 (issue 149): the selection rules name the frontier models, sonnet and opus on Sonnet 5.6 and Opus 5.6, and an astra option on GPT-6.3 Astra, usually not chosen (20:44); route.v23's words are otherwise kept; measured before landing on the route and mark cases, five runs of each pack: 57 to 59 of 79 right against 59 to 60, the musts the same, astra never picked; a new compiled version goes live on landing (docs/development.md)))",
    "effort.v3: live",
    "work.v1: live",
    "focus.v1: live",
    "directive.v3: live (owner: decision of 2026-12-11 (issue 101): a question is never a standing record, and a record is kept only at 0.75 and up, asked below; a new compiled version goes live on landing (docs/development.md))",
    "onto.v2: off",
    "same_thing.v1: live",
    "two_things.v1: live",
    "same_kind.v1: live",
    "name_it.v1: live",
    "rerank.v1: off (by the config; on the ladder: live (owner: decision of 2026-10-04))",
    "families.v1: live",
    // Which tools a message needs (issue 137).
    "tools.v1: live",
    "heard.v1: live",
    "people.v2: off",
    "people_seen.v1: off",
    "content.v5: off",
    "delay.v1: live",
    // Off in this rig: `inbound_only` turns it off, because the reversibility
    // layer asks about every tool call (theseus-p5kln).
    "undo.v4: off",
    // DEFCON's judge (issue 87): asked by its tender alone, which a test's core does not start.
    "defcon.v1: live",
    // What a program call does beyond this machine (issue 98): asked at a program call's start and undo's raise.
    "call_kind.v1: live",
    "allow_said.v1: live",
    "task_words.v1: live",
    // Whether a turn goes in circles (issue 174): asked at a stall, and no turn here has one.
    "stuck.v1: live",
    "filing.v1: live",
    // Whether the root has a fix already (issue 160): asked before a self build alone.
    "same_fault.v1: live",
    "same_report.v1: live",
    "private.v1: live",
    "todo.v1: live",
    "help.v1: live",
    "keep.v1: live",
    "about_owner.v1: live",
];

/// A judgment row's answer to question `q`.
fn choice_of(d: &Value, q: &str) -> Value {
    d["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["question"] == q)
        .unwrap()["answer"]["choice"]
        .clone()
}

/// A person's message is judged in one request: the fake counts one call,
/// and its row (scoped `judge:classify`, keyed by its own id) carries the
/// state's blob and the whole call's cost. The turn's trace marks the
/// judgment with the id its row carries.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_persons_message_is_judged_in_one_request() {
    let jev = FakeJev::start().unwrap();
    jev.script(
        "kind",
        Jev::Choice {
            option: "new_ask".into(),
            confidence: 0.93,
        },
    );
    let r = rig_on(texts(1), Some(&jev), inbound_only);
    let res = turn(&r.core, None, "Write a function that adds two numbers.").await;
    let classify = until_inbound(&r.core.store, 1).await;
    assert_eq!(classify.len(), 1);
    assert_eq!(jev.connections(), 1, "one request for the message");
    let seen = jev.seen();
    assert_eq!(seen.len(), 1);
    let q = &seen[0].body["questions"];
    let ids: Vec<&String> = q.as_object().unwrap().keys().collect();
    assert!(ids.iter().any(|i| *i == "classify.v6/kind"), "{ids:?}");
    assert!(
        ids.iter().all(|i| i.starts_with("classify.v6/")),
        "classify.v6 alone: {ids:?}"
    );
    // No live tasks: `addressed_task` is not asked.
    assert!(!ids.iter().any(|i| i.ends_with("/addressed_task")));
    let row = &classify[0];
    let c = &row.data;
    // classify.v4 acts at its bars (the thread question, theseus-rha2).
    assert_eq!(row.kind, "judge.call");
    assert_eq!(c["pack"], "classify.v6");
    assert_eq!(c["mode"], "live");
    assert_eq!(c["point"], "inbound");
    assert_eq!(c["outcome"]["outcome"], "answered", "{c}");
    assert_eq!(row.session_id.as_deref(), Some(res.session_id.as_str()));
    assert_eq!(row.turn_id.as_deref(), Some(res.turn_id.as_str()));
    assert_eq!(choice_of(c, "kind"), "new_ask");
    // One blob, one call, one pack.
    let digest = c["state"]["sha256"].as_str().unwrap();
    assert_eq!(c["context"]["blob"].as_str(), Some(digest));
    assert_eq!(c["call"]["packs"], 1);
    let qc = c["questions"].as_u64().unwrap();
    assert_eq!(qc, 6);
    assert_eq!(c["call"]["questions"].as_u64(), Some(qc));
    // The call's whole cost is its one judgment's.
    let cc = c["cost_micros"].as_u64().unwrap();
    assert!(cc > 0, "{cc}");
    // The state: the message, from a private place's operator, no role yet.
    let state = std::fs::read_to_string(r.core.store.blobs().path(digest)).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["message"], "Write a function that adds two numbers.");
    assert_eq!(state["author"], "operator");
    assert_eq!(state["place_kind"], "cli (private)");
    assert_eq!(state["current_role"], "none");
    // The judgment marked on the turn's trace with its row's id.
    let marked = marks(&res.trace);
    assert_eq!(marked.len(), 1, "{marked:?}");
    assert_eq!(marked[0]["pack"], c["pack"]);
    assert_eq!(marked[0]["judgment"], c["id"]);
    assert_eq!(
        (marked[0]["point"].as_str(), marked[0]["mode"].as_str()),
        (Some("inbound"), Some("live"))
    );
    // One call, from the judge's budget.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let h = r.core.health().judge.unwrap();
    assert_eq!(h.packs, INBOUND_ALONE);
    assert_eq!((h.calls_today, h.failed_today), (1, 0));
    assert_eq!(h.spend_today_usd, theseus_judge::price::micros_to_usd(cc));
}

/// The second message's state reads the conversation so far: the previous
/// message, the last reply, and the minutes between.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_messages_state_reads_the_previous_message_and_the_reply() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(2), Some(&jev), inbound_only);
    let first = turn(&r.core, None, "Run the unit tests for the store.").await;
    until_inbound(&r.core.store, 1).await;
    turn(
        &r.core,
        Some(&first.session_id),
        "and the integration tests too",
    )
    .await;
    let classify = until_inbound(&r.core.store, 2).await;
    let digest = classify[1].data["state"]["sha256"].as_str().unwrap();
    let state = std::fs::read_to_string(r.core.store.blobs().path(digest)).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["message"], "and the integration tests too");
    assert_eq!(
        state["previous_human_message"],
        "Run the unit tests for the store."
    );
    assert_eq!(state["last_reply"], "Done: answer 0.");
    assert_eq!(state["minutes_since_last_message"], 0);
}

/// Issue 101, part 2: the state's HERE is the place's own conversation, read through the view. The first message
/// of a place has none and says so (no previous message, no last reply); the third carries the two exchanges
/// before it, oldest first, both sides, and the previous message and last reply are HERE's newest.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn here_is_the_places_own_conversation_and_a_first_message_borrows_nothing() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(3), Some(&jev), inbound_only);
    let first = turn(&r.core, None, "Water the tomatoes in the north bed.").await;
    let rows = until_inbound(&r.core.store, 1).await;
    let state_of = |row: &LedgerRow| -> Value {
        let digest = row.data["state"]["sha256"].as_str().unwrap();
        serde_json::from_str(&std::fs::read_to_string(r.core.store.blobs().path(digest)).unwrap())
            .unwrap()
    };
    let s1 = state_of(&rows[0]);
    assert_eq!(s1["here"], theseus_judge::builders::HERE_NONE, "{s1}");
    assert!(s1.get("previous_human_message").is_none() && s1.get("last_reply").is_none());
    turn(&r.core, Some(&first.session_id), "Now the beans.").await;
    until_inbound(&r.core.store, 2).await;
    turn(&r.core, Some(&first.session_id), "and the squash").await;
    let rows = until_inbound(&r.core.store, 3).await;
    let s3 = state_of(&rows[2]);
    let here = s3["here"].as_array().expect("a list");
    assert_eq!(here.len(), 2, "{s3}");
    assert_eq!(here[0]["said"], "Water the tomatoes in the north bed.");
    assert_eq!(here[1]["said"], "Now the beans.");
    assert_eq!(here[1]["who"], "operator");
    assert_eq!(here[1]["reply"], "Done: answer 1.");
    assert_eq!(s3["previous_human_message"], "Now the beans.");
    assert_eq!(s3["last_reply"], "Done: answer 1.");
    assert!(
        s3.get("everywhere").is_none(),
        "the shared state never carries other places"
    );
}

/// The operator's names (`[privacy] sensitive_names`) ride Jev's state as
/// `data_names` (route.v8's `data` question, theseus-a1wvq.2); with none configured the
/// state has no such key, so it is the one before, byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_operators_names_ride_the_state_only_when_configured() {
    let state_of = |r: &crate::tests_judge::Rig| {
        let rows = scoped(&r.core.store, "judge:classify");
        let digest = rows[0].1.data["state"]["sha256"]
            .as_str()
            .unwrap()
            .to_string();
        let text = std::fs::read_to_string(r.core.store.blobs().path(&digest)).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(1), Some(&jev), |c| {
        inbound_only(c);
        c.privacy.sensitive_names = vec!["Acme".into()];
    });
    turn(&r.core, None, "Summarise the Widgetco release notes.").await;
    until_inbound(&r.core.store, 1).await;
    let state = state_of(&r);
    assert_eq!(state["data_names"]["private"], serde_json::json!(["Acme"]));

    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(1), Some(&jev), inbound_only);
    turn(&r.core, None, "Summarise the release notes.").await;
    until_inbound(&r.core.store, 1).await;
    assert!(state_of(&r).get("data_names").is_none());
}

/// A slash command is no person's message to judge: it makes no call, and
/// the message after it makes one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slash_command_is_not_judged() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(2), Some(&jev), inbound_only);
    let slash = turn(&r.core, None, "/status").await;
    assert!(marks(&slash.trace).is_empty());
    let next = turn(&r.core, Some(&slash.session_id), "What changed today?").await;
    let classify = until_inbound(&r.core.store, 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(jev.connections(), 1);
    assert_eq!(classify.len(), 1);
    assert_eq!(classify[0].turn_id.as_deref(), Some(next.turn_id.as_str()));
}

/// The retired thread address is a message like any other (issue 44): `/t harbour-log …`, submitted through
/// `turn.submit` as a person types it, is judged at the inbound point, with its whole literal text, while a
/// genuine slash command still is not (`a_slash_command_is_not_judged`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_begins_with_the_retired_thread_address_is_judged() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(1), Some(&jev), inbound_only);
    let said = "/t harbour-log remember the north-wall measurement";
    let res =
        crate::tests_routines::rpc(&r.core, "turn.submit", serde_json::json!({"input": said}))
            .await
            .unwrap();
    let classify = until_inbound(&r.core.store, 1).await;
    assert_eq!(classify.len(), 1, "{classify:?}");
    assert_eq!(classify[0].turn_id.as_deref(), res["turn_id"].as_str());
    assert!(jev.connections() >= 1, "the inbound pack was asked");
}

/// A task's first turn (its brief, which its parent wrote), the wake's turn
/// that continues it, and the parent's turn its report starts are no
/// person's messages: only the parent's own message is judged.
#[tokio::test]
async fn a_tasks_first_turn_a_wakes_turn_and_a_reports_turn_are_not_judged() {
    use crate::tests_task_wakes::{exec, life_with, parked, until};
    use theseus_kernel::ExecState;
    let jev = FakeJev::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let l = life_with(dir.path(), |p| {
        p.cfg.judge.enabled = true;
        p.cfg.judge.api_base = jev.base();
        inbound_only(&mut p.cfg);
        p.secrets = board();
    });
    let (parent, task) = parked(&l.core, "CHILD AGAIN 3s: check the build").await;
    let pid = task.parent.clone().unwrap();
    until("the task's report and the parent's turn", 30, || {
        let p = exec(&l.core, &pid);
        exec(&l.core, &task.id).state == ExecState::Complete
            && p.turns == 2
            && p.state == ExecState::Waiting
    })
    .await;
    assert_eq!(
        exec(&l.core, &task.id).turns,
        2,
        "the first turn, and the wake's"
    );
    assert_eq!(
        crate::tests_task_wakes::rows(&l.core, "wake.fired").len(),
        1
    );
    // The sink's window, and then some.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let classify = scoped(&l.core.store, "judge:classify");
    assert_eq!(classify.len(), 1, "the parent's message alone");
    assert_eq!(classify[0].1.session_id.as_deref(), Some(parent.as_str()));
    assert_eq!(jev.connections(), 1);
    l.stop().await;
}

/// With the judge on, a judged plain turn still counts 5 frames of its own
/// (its trace's `frames`), and the WAL holds no more for it: the judgments'
/// rows ride in the sink's own frame.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_judged_turn_keeps_its_frame_budget() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(2), Some(&jev), |_| {});
    let first = turn(&r.core, None, "warm up").await;
    until_inbound(&r.core.store, 1).await;
    // The first turn's loop.v3 judgment, and the sink's frame after it.
    let t0 = Instant::now();
    while scoped(&r.core.store, "judge:loop").is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let before = r.core.store.stats().unwrap().frames_appended;
    let res = turn(&r.core, Some(&first.session_id), "hi").await;
    let frames = r.core.store.stats().unwrap().frames_appended - before;
    assert_eq!(res.loops, 1);
    assert_eq!(
        marks(&res.trace).len(),
        6,
        "judged: the inbound point's five marks (classify and route.v14's four packs, 25e), and loop.v3's at the turn's end (23b)"
    );
    let own = res.trace.as_ref().unwrap().attrs["frames"].as_u64();
    assert_eq!(own, Some(4), "the turn's own frames");
    assert!(frames <= 4, "a judged plain turn wrote {frames} frames");
    until_inbound(&r.core.store, 2).await;
}

/// What each fake mode leaves on the judgment: its error class, and the
/// turn's request and result as they are with the judge off. A turn waits
/// on none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_jev_is_recorded_by_its_class_and_changes_no_turn() {
    let off_rig = rig_on(texts(1), None, |_| {});
    let base = turn(&off_rig.core, None, "Say done.").await;
    let base_req = serde_json::to_value(&off_rig.fake.requests()[0]).unwrap();
    assert!(marks(&base.trace).is_empty(), "the judge off marks nothing");
    for (mode, class) in [
        (FakeMode::Down, "network"),
        (FakeMode::Slow(Duration::from_secs(10)), "timeout"),
        (
            FakeMode::RateLimited {
                retry_after_secs: 7,
            },
            "rate_limited",
        ),
        (FakeMode::Malformed, "malformed"),
    ] {
        let jev = FakeJev::start().unwrap();
        jev.set_mode(mode.clone());
        // A turn that waited on a slow Jev would wait out the whole call, 5 s;
        // one that does not takes its own time, which load can stretch past a
        // second, never to 3 s.
        let r = rig_on(texts(1), Some(&jev), |c| {
            inbound_only(c);
            c.judge.total_secs = 5;
        });
        let t0 = Instant::now();
        let res = turn(&r.core, None, "Say done.").await;
        let took = t0.elapsed();
        assert!(
            took < Duration::from_secs(3),
            "{mode:?}: the turn took {took:?}"
        );
        assert_eq!(
            (
                &res.output,
                &res.stop_reason,
                res.loops,
                res.usage.clone(),
                res.cost_usd
            ),
            (
                &base.output,
                &base.stop_reason,
                base.loops,
                base.usage.clone(),
                base.cost_usd
            ),
            "{mode:?}: the turn's result"
        );
        let req = serde_json::to_value(&r.fake.requests()[0]).unwrap();
        assert_eq!(req, base_req, "{mode:?}: the turn's request");
        let classify = until_inbound(&r.core.store, 1).await;
        let d = &classify[0].data;
        assert_eq!(d["outcome"]["outcome"], "failed", "{mode:?}: {d}");
        assert_eq!(d["outcome"]["class"], class, "{mode:?}: {d}");
        assert_eq!(jev.connections(), 1, "{mode:?}: one call");
        // The call is booked by `judge_loop`'s own task as it ends, so a row can be seen before
        // the books say so: wait for them, as long as the judgment itself got.
        let t_books = std::time::Instant::now();
        let books = loop {
            let h = r.core.health().judge.unwrap();
            let books = (h.calls_today, h.failed_today);
            if books == (1, 1) || t_books.elapsed() >= Duration::from_secs(60) {
                break books;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(books, (1, 1), "{mode:?}");
        assert!(kinds(&r.core.store, "judge.circuit").is_empty());
    }
}

/// The inbound packs off: no call, and nothing marked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_inbound_packs_off_call_nothing() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(1), Some(&jev), |c| {
        inbound_only(c);
        for p in crate::judge::inbound::PACKS {
            c.judge.packs.insert(p.into(), off());
        }
    });
    let res = turn(&r.core, None, "Say done.").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(marks(&res.trace).is_empty());
    assert_eq!(jev.connections(), 0);
    assert!(scoped(&r.core.store, "judge:classify").is_empty());
}

/// The inbound batch asks `classify.v5` (issue 46): its questions, under its own name, and neither `thread`
/// nor `scope`; the row is v5's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_inbound_batch_asks_classify_v5() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(1), Some(&jev), inbound_only);
    turn(&r.core, None, "Write a function that adds two numbers.").await;
    let classify = until_inbound(&r.core.store, 1).await;
    let seen = jev.seen();
    let ids: Vec<&String> = seen[0].body["questions"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert!(ids.iter().any(|i| *i == "classify.v6/kind"), "{ids:?}");
    assert!(ids.iter().all(|i| i.starts_with("classify.v6/")), "{ids:?}");
    assert!(
        !ids.iter()
            .any(|i| i.ends_with("/thread") || i.ends_with("/scope")),
        "{ids:?}"
    );
    assert_eq!(classify[0].data["pack"], "classify.v6");
}
