//! `split.v1` (theseus-z9mze.5; promoted by theseus-h66v4.6): Jev is asked whether the work a message
//! asks for divides by area. It is asked beside the route pack, in its lane, and its answer is the
//! fan-out cue, also on a turn whose model he chose (issue 176).

use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::ledger::LedgerRow;
use crate::tests_injection_tiers::tiered;
use crate::tests_judge::kinds;
use crate::tests_route::{mode, turn};

const OPEN: &str = "Audit every mooring on the outer wall and say which were checked.";

fn say(jev: &FakeJev, option: &str, confidence: f64) {
    jev.script(
        "split",
        Jev::Choice {
            option: option.into(),
            confidence,
        },
    );
}

/// The `split.v1` judgments, in the order they were recorded.
fn judged(r: &crate::tests_route::Rig) -> Vec<LedgerRow> {
    kinds(&r.core.store, "judge.call")
        .into_iter()
        .filter(|j| j.data["pack"] == "split.v1")
        .collect()
}

async fn until_judged(r: &crate::tests_route::Rig, n: usize) {
    let t0 = Instant::now();
    while judged(r).len() < n {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{n} split judgments"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn choice(j: &LedgerRow) -> Value {
    j.data["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["question"] == "split")
        .unwrap_or_else(|| panic!("no split answer in {}", j.data))["answer"]["choice"]
        .clone()
}

/// Under route.v10 (theseus-h66v4.6) the split is promoted: asked in the route lane with its own
/// state beside the route pack, and the turn waits for it, so
/// its answer is on the verdict the cue reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_split_is_asked_with_the_route_pack_and_decides() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    say(&jev, "splits_by_area", 0.95);
    let o = crate::tests_route_open::open(&jev, 1, |_| {});
    let res = turn(&o.r.core, None, OPEN, None).await;
    until_judged(&o.r, 1).await;
    let got = judged(&o.r);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].data["mode"], "live");
    assert_eq!(got[0].turn_id.as_deref(), Some(res.turn_id.as_str()));
    assert_eq!(choice(&got[0]), "splits_by_area");
    // Not in classify's request any more: a state of its own, asked beside the route pack's.
    let seen = jev.seen();
    let split_req: Vec<_> = seen
        .iter()
        .filter(|s| s.body["questions"].get("split.v1/split").is_some())
        .collect();
    assert!(!split_req.is_empty());
    assert!(split_req
        .iter()
        .all(|s| s.body["questions"].get("classify.v6/kind").is_none()));
    // The effort and the task type are asked too, each with its own state.
    for q in ["effort.v2/effort", "work.v1/work"] {
        assert!(
            seen.iter().any(|s| s.body["questions"].get(q).is_some()),
            "{q} was asked"
        );
    }
    let cue = kinds(&o.r.core.store, "fan_out.cue");
    assert_eq!(cue.len(), 1);
    assert_eq!(cue[0].data["split"], "splits_by_area");
}

/// A turn whose model he chose is asked no route, no effort, no work and no focus, and its split is
/// asked all the same, and decides (issue 176).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_model_he_chose_is_asked_its_split_alone_and_the_split_decides() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    say(&jev, "splits_by_area", 0.95);
    let o = crate::tests_route_open::open(&jev, 1, |_| {});
    let res = turn(&o.r.core, None, OPEN, Some("fable")).await;
    assert_eq!(res.route.unwrap().reason, "pinned");
    until_judged(&o.r, 1).await;
    for s in jev.seen() {
        let asked = s.body["questions"].as_object().unwrap();
        for gone in ["route.", "effort.", "work.", "focus."] {
            assert!(!asked.keys().any(|q| q.starts_with(gone)), "{asked:?}");
        }
    }
    let cue = kinds(&o.r.core.store, "fan_out.cue");
    assert_eq!(cue.len(), 1);
    assert_eq!(cue[0].data["split"], "splits_by_area");
}

/// So is a turn his correction places: it runs where he said, and its split is waited for and decides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrected_turn_waits_for_its_split_and_the_split_decides() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    let o = crate::tests_route_open::open(&jev, 2, |_| {});
    let first = turn(&o.r.core, None, "Say done.", None).await;
    let before = jev.seen().len();
    let steer = crate::correction::Steering {
        steer: crate::correction::Steer::Profile("fable".into()),
        follows: "sonnet".into(),
    };
    let sid = &first.session_id;
    o.r.core.runner.judge.corrections.set_pending(sid, steer);
    say(&jev, "splits_by_area", 0.95);
    let res = turn(&o.r.core, Some(sid), OPEN, None).await;
    assert_eq!(res.route.unwrap().reason, "correction");
    for s in &jev.seen()[before..] {
        let asked = s.body["questions"].as_object().unwrap();
        assert!(!asked.keys().any(|q| q.starts_with("route.")), "{asked:?}");
    }
    let cue = kinds(&o.r.core.store, "fan_out.cue").pop().unwrap();
    assert_eq!(cue.turn_id.as_deref(), Some(res.turn_id.as_str()));
    assert_eq!(cue.data["split"], "splits_by_area");
}

/// A yes says nothing to a profile that is not offered the tool: the route picked it after the split was asked. Where
/// his correction names it, the split is not asked at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_that_cannot_start_helpers_is_not_told_to() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    say(&jev, "splits_by_area", 0.95);
    let o = crate::tests_route_open::open(&jev, 2, |c| {
        c.set_profile_tools("sonnet", &["fs.read", "fs.list"]);
    });
    let first = turn(&o.r.core, None, OPEN, None).await;
    assert_eq!(first.profile, "sonnet");
    let cues = || kinds(&o.r.core.store, "fan_out.cue");
    let fired: Vec<bool> = cues().iter().map(|c| c.data["fired"] == true).collect();
    assert_eq!(fired, [false]);
    let steer = crate::correction::Steering {
        steer: crate::correction::Steer::Profile("sonnet".into()),
        follows: "fable".into(),
    };
    let sid = &first.session_id;
    o.r.core.runner.judge.corrections.set_pending(sid, steer);
    let before = jev.seen().len();
    turn(&o.r.core, Some(sid), OPEN, None).await;
    let asked =
        |q: &str| (jev.seen()[before..].iter()).any(|s| s.body["questions"].get(q).is_some());
    assert!(!asked("split.v1/split"));
    assert_eq!(cues().len(), 1);
}

/// Where no helper can be started (a place others read is not offered the tool), the split is not asked: a yes would
/// have no use.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_place_that_cannot_start_helpers_is_not_asked_its_split() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    say(&jev, "splits_by_area", 0.95);
    let o = crate::tests_route_open::open(&jev, 1, |_| {});
    let c = &o.r.core;
    let rec = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    c.store.put_session(&rec.session_id, &rec).unwrap();
    c.outbox
        .bind_place("channel:555000111", &rec.session_id)
        .unwrap();
    turn(c, Some(&rec.session_id), OPEN, None).await;
    let asked = |q: &str| (jev.seen().iter()).any(|s| s.body["questions"].get(q).is_some());
    assert!(asked("route.v24/model") && !asked("split.v1/split"));
    assert!(kinds(&c.store, "fan_out.cue").is_empty());
}

/// A profile he pinned with a tool set of its own is offered that set whole: neither its tools nor its split is asked,
/// where the set starts no helpers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_profile_with_its_own_tools_is_asked_neither_tools_nor_split() {
    for (own, asks) in [(true, false), (false, true)] {
        let jev = FakeJev::start().unwrap();
        let set = |c: &mut crate::Config| {
            if own {
                c.set_profile_tools("fable", &["fs.read", "fs.list"]);
            }
        };
        let r = crate::tests_route::rig_parts(Some(&jev), 1, set, |p| {
            p.cfg.tools.defer.enabled = true;
        });
        turn(&r.core, None, OPEN, Some("fable")).await;
        let asked = |p: &str| {
            let of =
                |s: &theseus_judge::fake::Seen| s.body["questions"].as_object().unwrap().clone();
            jev.seen()
                .iter()
                .flat_map(of)
                .any(|(q, _)| q.starts_with(p))
        };
        // The turn does not wait for either: both are on their way when it ends.
        let both = || asked("split.v1/") && asked("tools.v1/");
        if asks {
            crate::test_support::until("both are asked", both).await;
        }
        assert_eq!(
            (asked("split.v1/"), asked("tools.v1/")),
            (asks, asks),
            "{own}"
        );
    }
}

/// A slash command is no ask to divide: it is not judged, so nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slash_command_is_not_asked_whether_it_splits() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "deep_coding", 0.95);
    let r = tiered(&jev, 1, true, |_| {});
    let _ = turn(&r.core, None, "/status", None).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(judged(&r).is_empty());
}
