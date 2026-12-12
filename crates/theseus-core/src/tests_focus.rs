//! `focus.v1` in shadow (issue 107) on the daemon's own turn path: every person's message is judged for its focus
//! in a request of its own, sent only after the point's route lane has answered; the judgment is recorded in
//! shadow with ids and numbers in its row; and the other packs' requests are the ones they were.

use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::store::Store;
use crate::tests_route::{rig, turn};
use crate::tests_route_open::says;

/// Wait (on the runtime's timer) until the `judge:focus` scope has `n` rows, and return their data.
async fn focus_rows(store: &Store, n: usize) -> Vec<Value> {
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
fn requests(jev: &FakeJev) -> Vec<Vec<String>> {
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

fn asks(keys: &[String], pack: &str) -> bool {
    keys.iter().any(|k| k.starts_with(&format!("{pack}/")))
}

/// Two messages: each is judged for its focus, in shadow, in a request that asks focus.v1 alone and goes out
/// after that message's route request. The row holds the answer's option and probabilities and the context's
/// numbers; the second message's state held the first exchange as HERE.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_message_is_judged_for_focus_in_shadow_after_its_route_request() {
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
        assert_eq!(row["mode"].as_str(), Some("shadow"), "{row}");
        assert_eq!(row["context"]["on_path_ms"].as_u64(), Some(0), "{row}");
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
    // Each focus request asks focus.v1 alone, and follows the route request of its message.
    let seen = requests(&jev);
    let route: Vec<usize> = (0..seen.len())
        .filter(|&i| asks(&seen[i], "route.v15"))
        .collect();
    let focus: Vec<usize> = (0..seen.len())
        .filter(|&i| asks(&seen[i], "focus.v1"))
        .collect();
    assert_eq!((route.len(), focus.len()), (2, 2), "{seen:?}");
    for (r, f) in route.iter().zip(&focus) {
        assert!(
            r < f,
            "the focus request goes after its route request: {seen:?}"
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

/// The focus request waits for the route verdict, not merely for the route request to start (the first review's
/// note 3): with every request about the message held, the route lane's request is seen and focus.v1's is not;
/// once the route lane is released, focus.v1's request comes, after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_focus_request_waits_for_the_route_verdict() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 1, |c| c.routing.max_wait_ms = 10_000);
    r.core.runner.judge.focus_in_tests();
    says(&jev, "sonnet", "high", 0.95);
    jev.hold_when("Rename the lantern module");
    let asked = turn(&r.core, None, "Rename the lantern module to beacon.", None);
    let watch = async {
        let t0 = Instant::now();
        while !requests(&jev).iter().any(|k| asks(k, "route.v15")) {
            assert!(t0.elapsed() < Duration::from_secs(20));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let held = requests(&jev);
        assert!(
            held.iter().all(|k| !asks(k, "focus.v1")),
            "no focus request while the route verdict is held: {held:?}"
        );
        // Released: the route lane answers, then focus.v1 asks (and is held in its turn, its state holding the
        // message): release until its row lands.
        let t0 = Instant::now();
        loop {
            jev.release();
            let rows = r.core.store.scope_after("judge:focus", 0).unwrap();
            if !rows.is_empty() {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(20));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let (res, ()) = tokio::join!(asked, watch);
    assert_eq!(res.profile, "sonnet");
    let seen = requests(&jev);
    let route = seen.iter().position(|k| asks(k, "route.v15")).unwrap();
    let focus = seen.iter().position(|k| asks(k, "focus.v1")).unwrap();
    assert!(route < focus, "{seen:?}");
}
