//! The route reads the focus answer (issue 115), through the core: a sure answer marks each earlier exchange of the
//! route state `in focus` or `background` and says what it found; an unsure one leaves the state as it was; and an
//! answer later than its bound holds the route no longer than the bound, leaves the state as it was, and is still
//! recorded, said to be late.

use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::builders::{BACKGROUND, IN_FOCUS, SAID_NEW};
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::store::Store;
use crate::tests_focus::{asks, focus_rows};
use crate::tests_route::{rig, turn};
use crate::tests_route_open::says;

/// The route lane's requests' states, in the order Jev saw them.
fn route_states(jev: &FakeJev) -> Vec<String> {
    jev.seen()
        .iter()
        .filter(|s| {
            let keys: Vec<String> = s.body["questions"]
                .as_object()
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            asks(&keys, "route.v16")
        })
        .map(|s| s.body["state"].to_string())
        .collect()
}

/// Wait (on the runtime's timer) until the `judge:route` scope has `n` rows, and return their data.
async fn route_rows(store: &Store, n: usize) -> Vec<Value> {
    let t0 = Instant::now();
    loop {
        let rows: Vec<Value> = store
            .scope_after("judge:route", 0)
            .unwrap()
            .into_iter()
            .filter_map(|r| r.decode::<crate::ledger::LedgerRow>().ok())
            .map(|r| r.data)
            .collect();
        if rows.len() >= n {
            return rows;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{rows:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn focus_says(jev: &FakeJev, option: &str, confidence: f64) {
    jev.script(
        "focus",
        Jev::Choice {
            option: option.into(),
            confidence,
        },
    );
}

/// Two messages, the focus judgment sure the second starts a new subject: the second's route state marks the first
/// exchange `background` and says what the focus judgment found, and its row says what the route read. The first
/// message, with nothing earlier to mark, has a route state with no mark at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sure_new_subject_marks_the_earlier_exchange_background_in_the_route_state() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |_| {});
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    focus_says(&jev, "new", 0.92);
    let one = turn(&r.core, None, "Find why the importer leaks memory.", None).await;
    focus_rows(&r.core.store, 1).await;
    turn(&r.core, Some(&one.session_id), "What is 15% of 240?", None).await;
    let states = route_states(&jev);
    assert_eq!(states.len(), 2, "{states:?}");
    assert!(
        !states[0].contains(BACKGROUND) && !states[0].contains(IN_FOCUS),
        "nothing earlier to mark: {}",
        states[0]
    );
    assert!(states[1].contains(BACKGROUND), "{}", states[1]);
    assert!(!states[1].contains(IN_FOCUS), "{}", states[1]);
    assert!(states[1].contains(SAID_NEW), "{}", states[1]);
    let rows = route_rows(&r.core.store, 2).await;
    let read = &rows[1]["context"]["focus"];
    assert_eq!(read["read"].as_str(), Some("new"), "{read}");
    assert_eq!(read["sure"].as_bool(), Some(true), "{read}");
    assert_eq!(read["marked"].as_bool(), Some(true), "{read}");
    assert_eq!(read["late"].as_bool(), Some(false), "{read}");
}

/// An answer under its confirm bar marks nothing: the route state is the one it was without a focus answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsure_focus_answer_leaves_the_route_state_unmarked() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |_| {});
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    focus_says(&jev, "new", 0.30);
    let one = turn(&r.core, None, "Find why the importer leaks memory.", None).await;
    focus_rows(&r.core.store, 1).await;
    turn(&r.core, Some(&one.session_id), "What is 15% of 240?", None).await;
    let states = route_states(&jev);
    assert_eq!(states.len(), 2, "{states:?}");
    assert!(
        !states[1].contains(BACKGROUND) && !states[1].contains(SAID_NEW),
        "{}",
        states[1]
    );
    let rows = route_rows(&r.core.store, 2).await;
    let read = &rows[1]["context"]["focus"];
    assert_eq!(read["sure"].as_bool(), Some(false), "{read}");
    assert_eq!(read["marked"].as_bool(), Some(false), "{read}");
}

/// A focus answer later than its bound: the route lane waits the bound and no longer, asks without marks, and says
/// it was late; the focus judgment is still recorded, its row saying it was late and that the turn waited the bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_focus_answer_holds_the_route_its_bound_and_no_longer() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |_| {});
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    focus_says(&jev, "new", 0.92);
    let one = turn(&r.core, None, "Find why the importer leaks memory.", None).await;
    focus_rows(&r.core.store, 1).await;
    // A request of one pack's (focus.v1 alone) answers in 3 s; the route lane's (several packs') at once.
    jev.set_latency(Duration::from_secs(3), Duration::ZERO);
    turn(&r.core, Some(&one.session_id), "What is 15% of 240?", None).await;
    let rows = route_rows(&r.core.store, 2).await;
    let read = &rows[1]["context"]["focus"];
    assert_eq!(read["late"].as_bool(), Some(true), "{read}");
    assert_eq!(read["marked"].as_bool(), Some(false), "{read}");
    let waited = read["waited_ms"].as_u64().unwrap();
    let bound = crate::judge::focus::FOCUS_WAIT.as_millis() as u64;
    assert!(
        (bound..bound + 1_500).contains(&waited),
        "waited {waited} ms for a {bound} ms bound"
    );
    let states = route_states(&jev);
    assert!(!states[1].contains(BACKGROUND), "{}", states[1]);
    let focus = focus_rows(&r.core.store, 2).await;
    assert_eq!(focus[1]["context"]["focus"]["late"].as_bool(), Some(true));
    assert_eq!(focus[1]["context"]["on_path_ms"].as_u64(), Some(bound));
}
