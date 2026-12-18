//! `focus.v1` on the daemon's own turn path (issue 107, read by the route since issue 115): every person's message is
//! judged for its focus in a request of its own, sent BEFORE the point's route lane, which reads its answer; the
//! judgment is recorded with ids and numbers in its row; and the other packs' requests are the ones they were.
//! `tests_focus_route` holds the marks the answer gives the route state.

use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::store::Store;
use crate::tests_route::{rig, turn};
use crate::tests_route_open::says;

/// Wait (on the runtime's timer) until the `judge:focus` scope has `n` rows, and return their data.
pub(crate) async fn focus_rows(store: &Store, n: usize) -> Vec<Value> {
    let t0 = Instant::now();
    loop {
        let rows: Vec<Value> = store
            .scope_after("judge:focus", 0)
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

/// The question keys of each request Jev saw, in the order it saw them.
pub(crate) fn requests(jev: &FakeJev) -> Vec<Vec<String>> {
    jev.seen()
        .iter()
        .map(|s| {
            let q = &s.body["questions"];
            let mut keys: Vec<String> = match q {
                Value::Object(m) => m.keys().cloned().collect(),
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x["id"].as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            keys.sort();
            keys
        })
        .collect()
}

pub(crate) fn asks(keys: &[String], pack: &str) -> bool {
    keys.iter().any(|k| k.starts_with(&format!("{pack}/")))
}

/// Two messages: each is judged for its focus in a request that asks focus.v1 alone and goes out before that
/// message's route request, which reads it (issue 115). The row holds the answer's option and probabilities, the
/// context's numbers and the wait it put on the turn's path; the second message's state held the first exchange as
/// HERE.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_message_is_judged_for_focus_before_its_route_request_which_reads_it() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |_| {});
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    jev.script(
        "focus",
        Jev::Choice {
            option: "maintain".into(),
            confidence: 0.88,
        },
    );
    let one = turn(&r.core, None, "Rename the lantern module to beacon.", None).await;
    focus_rows(&r.core.store, 1).await;
    let two = turn(
        &r.core,
        Some(&one.session_id),
        "Thanks, that is perfect.",
        None,
    )
    .await;
    assert_eq!(two.profile, "sonnet");
    let rows = focus_rows(&r.core.store, 2).await;
    for row in &rows {
        assert_eq!(row["pack"].as_str(), Some("focus.v1"), "{row}");
        assert_eq!(
            row["context"]["read_by"].as_str(),
            Some("route.v23"),
            "{row}"
        );
        assert_eq!(
            row["context"]["focus"]["late"].as_bool(),
            Some(false),
            "it answered within its bound on the turn's path: {row}"
        );
        assert!(row["context"]["focus"]["build_ms"].is_u64(), "{row}");
        assert!(row["context"]["focus"]["topics"].is_array(), "{row}");
    }
    let heres: Vec<u64> = rows
        .iter()
        .filter_map(|r| r["context"]["focus"]["here"].as_u64())
        .collect();
    assert_eq!(
        heres,
        [0, 1],
        "the second message's state holds the first exchange"
    );
    let text = rows[1].to_string();
    assert!(text.contains("maintain"), "{text}");
    for word in ["lantern", "beacon", "perfect"] {
        assert!(
            !text.contains(word),
            "the row holds no word of the messages: {text}"
        );
    }
    // Each focus request asks focus.v1 alone, and goes before the route request of its message.
    let seen = requests(&jev);
    let route: Vec<usize> = (0..seen.len())
        .filter(|&i| asks(&seen[i], "route.v23"))
        .collect();
    let focus: Vec<usize> = (0..seen.len())
        .filter(|&i| asks(&seen[i], "focus.v1"))
        .collect();
    assert_eq!((route.len(), focus.len()), (2, 2), "{seen:?}");
    for (r, f) in route.iter().zip(&focus) {
        assert!(
            f < r,
            "the focus request goes before its route request: {seen:?}"
        );
        assert!(
            seen[*f].iter().all(|k| k.starts_with("focus.v1/")),
            "{seen:?}"
        );
    }
}

/// The other packs' requests are the ones they were: with focus.v1 on, Jev sees the same requests asking the
/// same questions as with it off, and one more, focus.v1's own. The turn runs where it ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_other_packs_requests_are_unchanged() {
    let mut runs = Vec::new();
    for on in [false, true] {
        let jev = FakeJev::start().unwrap();
        let r = rig(Some(&jev), 1, |_| {});
        if on {
            r.core.runner.judge.focus_in_tests();
        }
        says(&jev, "opus", "max", 0.95);
        let one = turn(
            &r.core,
            None,
            "Review the segment format for mistakes.",
            None,
        )
        .await;
        assert_eq!(one.profile, "opus");
        if on {
            focus_rows(&r.core.store, 1).await;
        }
        let mut others: Vec<Vec<String>> = requests(&jev)
            .into_iter()
            .filter(|k| !asks(k, "focus.v1"))
            .collect();
        others.sort();
        runs.push((others, requests(&jev).len()));
    }
    assert_eq!(runs[0].0, runs[1].0);
    assert_eq!(runs[1].1, runs[0].1 + 1);
}

/// A message whose pack is off asks nothing of focus.v1 (`JudgeService::focus_wanted`), as a continuation, a task's
/// message and Theseus's own never do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn focus_is_not_asked_when_its_pack_is_off() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 1, |c| {
        c.judge.packs.insert(
            crate::judge::focus::FOCUS_PACK.into(),
            crate::tests_judge::off(),
        );
    });
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    turn(&r.core, None, "Rename the lantern module to beacon.", None).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(requests(&jev).iter().all(|k| !asks(k, "focus.v1")));
}

/// The route request waits for the focus answer (issue 115), not merely for the focus request to start: with every
/// request about the message held, focus.v1's request is seen and the route lane's is not while the bound has not
/// passed; once released, the route lane's request comes, after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_route_request_waits_for_the_focus_answer() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 1, |_| {});
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    jev.hold_when("Rename the lantern module");
    let asked = turn(&r.core, None, "Rename the lantern module to beacon.", None);
    let watch = async {
        let t0 = Instant::now();
        while !requests(&jev).iter().any(|k| asks(k, "focus.v1")) {
            assert!(t0.elapsed() < Duration::from_secs(20));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let held = requests(&jev);
        assert!(
            held.iter().all(|k| !asks(k, "route.v23")),
            "no route request while the focus answer is held inside its bound: {held:?}"
        );
        // Released: focus.v1 answers, then the route lane asks (and is held in its turn, its state holding the
        // message): release until the focus row lands and the route lane has asked.
        let t0 = Instant::now();
        loop {
            jev.release();
            let rows = r.core.store.scope_after("judge:focus", 0).unwrap();
            if !rows.is_empty() && requests(&jev).iter().any(|k| asks(k, "route.v23")) {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(20));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let (res, ()) = tokio::join!(asked, watch);
    assert_eq!(res.profile, "sonnet");
    let seen = requests(&jev);
    let route = seen.iter().position(|k| asks(k, "route.v23")).unwrap();
    let focus = seen.iter().position(|k| asks(k, "focus.v1")).unwrap();
    assert!(focus < route, "{seen:?}");
}
