//! The classifications tool at every point (issue 118, bundle 246): every classification a point asks takes a draft,
//! and a draft placed in its root's place is the version that point asks (the route pack's included);
//! and a draft keeps every question and category code reads.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::FakeJev;
use theseus_judge::pack;

use super::classifications::{ask_of, words};
use crate::tests_judge::{rig_on, texts};
use crate::Core;

fn say(c: &Core, v: Value) -> String {
    words(c, &ask_of(&v).unwrap(), "ses_me", "trn_me").unwrap_or_else(|e| format!("REFUSED {e}"))
}

/// An embedded version's text as another version.
fn text_as(name: &str, version: u32) -> String {
    let (_, t) = pack::EMBEDDED.iter().find(|(n, _)| *n == name).unwrap();
    let from = name.rsplit_once(".v").unwrap();
    t.replace(
        &format!("\nversion = {}\n", from.1),
        &format!("\nversion = {version}\n"),
    )
}

/// The `judge.call` rows of `pack`, waited for.
async fn calls_of(c: &Core, pack: &str) -> Vec<crate::ledger::LedgerRow> {
    let t0 = Instant::now();
    loop {
        let got: Vec<_> = crate::tests_judge::kinds(&c.store, "judge.call")
            .into_iter()
            .filter(|j| j.data["pack"] == pack)
            .collect();
        if !got.is_empty() {
            return got;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{pack} was asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Every classification a point asks takes a draft (before bundle 246 the route pack, people, focus and the others
/// were refused, their points asking only the version code names); one no point asks does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_classification_a_point_asks_takes_a_draft() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    for root in crate::judge::ASKED_IN_PLACE {
        let (id, _) = root.rsplit_once(".v").unwrap();
        let d = say(
            c,
            json!({"do": "update", "classification": id, "toml": text_as(root, 101)}),
        );
        assert!(d.starts_with(&format!("Drafted {id}.v101")), "{root}: {d}");
        assert_eq!(
            c.runner.judge.placed_read(root, "ses_any"),
            root,
            "{root}: a draft stands nowhere until it is placed"
        );
    }
    for unasked in ["citation.v1", "precedence.v1"] {
        let (id, _) = unasked.rsplit_once(".v").unwrap();
        let d = say(
            c,
            json!({"do": "update", "classification": id, "toml": text_as(unasked, 101)}),
        );
        assert!(d.contains(&format!("no point asks {id}")), "{d}");
    }
}

/// A draft keeps what code reads of its classification: every question, its kind, and every category; its words,
/// descriptions and bars are its own, and a category may be added.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_keeps_every_question_and_category_code_reads() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    let route = crate::judge::inbound::ROUTE_PACK;
    let text = text_as(route, 101);
    let dropped = text.replace("  { id = \"haiku\",", "  { id = \"haiku_light\",");
    assert_ne!(dropped, text, "route names a haiku option");
    let refused = say(
        c,
        json!({"do": "update", "classification": "route", "toml": dropped}),
    );
    assert!(
        refused.contains("question \"model\" loses its category \"haiku\"")
            && refused.contains("code reads"),
        "{refused}"
    );
    let reworded = text.replace(
        "Pick the model whose description",
        "Choose the model whose description",
    );
    assert_ne!(reworded, text);
    let drafted = say(
        c,
        json!({"do": "update", "classification": "route", "toml": reworded}),
    );
    assert!(drafted.starts_with("Drafted route.v101"), "{drafted}");
}

/// A draft of the route pack placed in its place (the owner's press, since route acts) is the version the
/// message's inbound ask asks, and the root is not asked beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_route_draft_placed_in_its_roots_place_is_the_one_asked() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    let o = crate::tests_route_open::open(&jev, 2, |_| {});
    let c = &o.r.core;
    let route = crate::judge::inbound::ROUTE_PACK;
    let text = text_as(route, 101).replace(
        "Pick the model whose description",
        "Choose the model whose description",
    );
    let d = say(
        c,
        json!({"do": "update", "classification": "route", "toml": text}),
    );
    assert!(d.starts_with("Drafted route.v101"), "{d}");
    let asked = say(
        c,
        json!({"do": "place", "version": "route.v101", "move_to": "live"}),
    );
    assert!(asked.contains("owner's press"), "{asked}");
    let cards = c.confirm_list().unwrap();
    let card = cards
        .iter()
        .find(|q| q.reason.starts_with("Move route.v101 from off to live?"))
        .unwrap();
    c.confirm_action(&card.correlation_id, true, None, "cli")
        .unwrap();
    assert_eq!(c.runner.judge.placed_read(route, "ses_any"), "route.v101");
    let res = crate::tests_route::turn(c, None, "Look over the harbour charts.", None).await;
    let rows = calls_of(c, "route.v101").await;
    assert!(
        rows.iter()
            .any(|j| j.turn_id.as_deref() == Some(res.turn_id.as_str())),
        "the draft was asked for the turn"
    );
    assert!(
        !crate::tests_judge::kinds(&c.store, "judge.call")
            .iter()
            .any(|j| j.data["pack"] == route && j.turn_id.as_deref() == Some(res.turn_id.as_str())),
        "the root is not asked beside its placed draft"
    );
}

/// A version in a root's place is read as the root only when it was drafted on the owner's turn and his press made it
/// act (bundle 246, review r1): a split draft that does not act gives the turn no split answer (so no fan-out cue), one put
/// live does, a learned version the nightly loop moved live does not, and the root's own answer is read as always.
/// An older shipped version is never the root.
#[test]
fn a_version_that_does_not_act_in_a_roots_place_is_never_read_as_the_root() {
    use crate::judge::inbound::{verdict_of, SPLIT_PACK};
    use crate::tests_route_data::{choice, judgment};
    use theseus_judge::Mode;
    let route = judgment(vec![choice("model", "sonnet", 0.95)], false);
    let split = |pack: &str, mode: Mode| {
        let mut j = judgment(vec![choice("split", "splits_by_area", 0.95)], false);
        j.id = "jdg_split".into();
        j.pack = pack.into();
        j.mode = mode;
        if pack != SPLIT_PACK {
            j.context = json!({"drafted": true});
        }
        j
    };
    let read = |s| {
        verdict_of(&[route.clone(), s], "trn_1")
            .and_then(|v| v.split)
            .map(|p| p.choice)
    };
    assert_eq!(
        read(split(SPLIT_PACK, Mode::Measured)),
        Some("splits_by_area".into())
    );
    assert_eq!(read(split("split.v101", Mode::Measured)), None);
    assert_eq!(
        read(split("split.v101", Mode::Live)),
        Some("splits_by_area".into())
    );
    assert!(!crate::judge::reads_as(
        &split("split.v101", Mode::Measured),
        SPLIT_PACK
    ));
    // A version the nightly learning loop wrote and moved live is read by nothing, as before.
    let mut learned = split("split.v102", Mode::Live);
    learned.context = json!({});
    assert_eq!(read(learned), None);
    assert!(!crate::judge::of_root("security.v5", "security.v6"));
    assert!(crate::judge::of_root("security.v101", "security.v6"));
}

/// A version the nightly learning loop wrote and moved live itself is never asked at a point that asked only its root
/// before bundle 246 (heard's, here): there only a version drafted on the owner's turn stands, by his press. The
/// points that asked placed versions before still take the loop's (`placed`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_the_learning_loop_moved_is_never_asked_where_only_drafts_stand() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    let text = text_as("heard.v1", 101);
    let l = crate::judge::lineage::Learned {
        pack: std::sync::Arc::new(pack::Pack::parse(&text).unwrap()),
        text,
        parent: "heard.v1".into(),
        root: "heard.v1".into(),
        proposal: "prp_night".into(),
        at_ms: 1,
    };
    let f = crate::fact::judge_runs::PackVersioned { learned: &l };
    let mut rec = crate::fact::row(&f, None, None).unwrap();
    rec.key = Some(crate::judge::lineage::key(&l.name()));
    c.store
        .append(&[rec.scoped(&crate::judge::lineage::scope("heard.v1"))])
        .unwrap();
    c.runner.judge.lineage().add(l);
    c.promote_learned("heard.v101", "live", None, "prp_night", "replay", "n")
        .unwrap();
    let j = &c.runner.judge;
    assert_eq!(j.placed_read("heard.v1", "ses_x"), "heard.v101");
    assert!(!j.drafted("heard.v101"));
    assert_eq!(j.placed_draft("heard.v1", "ses_x"), "heard.v1");
}
