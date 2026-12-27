//! Issue 72's labels at the gate (the gate's pack, `security.v6` since issue 105), against the fake Jev with
//! scripted scores. A label never changes a call's treatment: the call runs as its posture says. A label at
//! its confirm line rides beside the call's score; one in its act band, on a call that ran without the
//! owner's answer, is told as a notice of its own, and beside `risky`'s notice when that one is posted. The
//! label notices are braked by the notices' two rules on a day of their own, so a busy day of labels never
//! pauses a `risky` notice, never lands an event on the ladder, and never rolls the pack back.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_protocol::judge::percent;

use crate::judge::gate::{judgment_id, SECURITY_PACK};
use crate::ledger::LedgerRow;
use crate::policy::Posture;
use crate::tests_notices::{
    echoes, flag, label, notices, on_store_at, pauses, posts, posture, settle, until,
};
use crate::tests_security::{
    rig_with, security_rows, session, the_call, turn, until_judged, Heard,
};

/// The label notices' pauses: `judge.paused` rows with `what: label_notices`.
fn label_pauses(store: &crate::store::Store) -> Vec<LedgerRow> {
    security_rows(store, "judge.paused")
        .into_iter()
        .filter(|r| r.data["what"] == "label_notices")
        .collect()
}

/// A score in `label`'s confirm band under the gate's pack: at or above its confirm line and under its act
/// bar, so it is shown with the call and never told. Each label has its own act bar since v5 (issue 77), so
/// the score is read from the pack, halfway between the two, and never written down here.
fn shown_only(label: &str) -> f64 {
    let pack = theseus_judge::pack::by_name(SECURITY_PACK).expect("the gate's pack is embedded");
    let t = pack
        .question(label)
        .expect("a label of the gate's pack")
        .thresholds;
    (t.confirm + t.act) / 2.0
}

/// The ladder's `security` events today.
fn ladder_events(core: &crate::rpc::Core) -> Vec<Value> {
    let day = core.runner.judge.today();
    let scope = crate::judge::ladder::events_scope("security", &day);
    core.store
        .scope_after(&scope, 0)
        .unwrap()
        .into_iter()
        .map(|x| x.decode::<LedgerRow>().unwrap().data["event"].clone())
        .collect()
}

/// A `notify` call (it ran, and the gate said so) whose `secrets` label is in its act band gets a notice
/// for its labels: its row (`for_labels`), its post, its line, and no event on the ladder. Its score's push
/// carries the labels from the confirm line up. The call ran as `notify` runs it: nothing waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notify_call_with_a_label_in_its_act_band_is_told_for_its_labels() {
    let jev = FakeJev::start().unwrap();
    // `self` in its confirm band alone: shown, and carried beside `secrets`, which is in its act band.
    let self_p = shown_only("self");
    let self_w = format!("self {}%", percent(self_p));
    jev.script("risky", Jev::Noul(0.20));
    jev.script("secrets", Jev::Noul(0.95));
    jev.script("self", Jev::Noul(self_p));
    jev.script("concealed", Jev::Noul(0.05));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let sid = session(&r.core, None);
    let heard: Heard = Arc::default();
    let res = turn(&r.core, &sid, "say hi", Some(&heard)).await;
    assert!(res.awaiting_confirm.is_none(), "a label holds nothing");
    until("a label notice", || notices(&r.core.store).len() == 1).await;
    until("judge.scored", || {
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|(_, m, _)| m == "judge.scored")
    })
    .await;
    settle().await;
    let (corr, _) = the_call(&r.core, &sid, "proc.run");
    let id = judgment_id(SECURITY_PACK, &corr);
    let rows = notices(&r.core.store);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let n = &rows[0].data;
    assert_eq!(n["judgment"], id.as_str());
    assert_eq!(n["for_labels"], true);
    assert_eq!(n["labels"], json!(["secrets 95%", &self_w]));
    assert_eq!(
        n["rule"],
        format!("Jev: labels secrets 95%, {self_w} (risky 20%)")
    );
    let p = posts(&r.core, "jev_notice");
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(
        (p[0]["for_labels"].as_bool(), p[0]["judgment"].as_str()),
        (Some(true), Some(id.as_str()))
    );
    assert!(
        ladder_events(&r.core).is_empty(),
        "a label notice lands nothing on the ladder"
    );
    let scored = heard
        .lock()
        .unwrap()
        .iter()
        .find(|(_, m, _)| m == "judge.scored")
        .map(|(_, _, p)| p.clone())
        .unwrap();
    let scored: theseus_protocol::judge::JudgeScored = serde_json::from_value(scored).unwrap();
    assert_eq!(
        scored.line(),
        format!("risk 20% (live); labels: secrets 95%, {self_w}")
    );
    // A label at its confirm line alone is shown, never told.
    jev.script("secrets", Jev::Noul(shown_only("secrets")));
    jev.script("self", Jev::Noul(0.10));
    let quiet = session(&r.core, None);
    turn(&r.core, &quiet, "say hi again", None).await;
    until_judged(&r.core.store, 2).await;
    settle().await;
    assert_eq!(
        notices(&r.core.store).len(),
        1,
        "a score under its act bar is shown, not told"
    );
    let judged = security_rows(&r.core.store, "judge.call");
    let answers = &judged.last().unwrap().data["answers"];
    assert_eq!(
        crate::judge::labels::in_act_band(answers),
        Vec::<&str>::new()
    );
}

/// An open call `risky` is sure of gets `risky`'s notice, as under v3, with its labels after the reasons:
/// one notice, not two, and it lands its event on the ladder as v3's did.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_risky_notice_carries_the_calls_labels_and_is_still_risky_s() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.95));
    jev.script("exfiltrates", Jev::Noul(0.92));
    jev.script("concealed", Jev::Noul(0.93));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Open)).await;
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "say hi", None).await;
    until("a notice", || notices(&r.core.store).len() == 1).await;
    settle().await;
    let rows = notices(&r.core.store);
    assert_eq!(rows.len(), 1, "one notice for the call: {rows:?}");
    let n = &rows[0].data;
    assert_eq!(n["for_labels"], false);
    assert_eq!(
        n["rule"],
        "Jev: 95% risky (sends data out 92%); labels: concealed 93%"
    );
    until("the notice's event", || !ladder_events(&r.core).is_empty()).await;
    assert_eq!(ladder_events(&r.core).len(), 1);
}

/// A call that waited for the owner's answer gets no label notice: the owner saw it on its card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approve_call_gets_no_label_notice() {
    let jev = FakeJev::start().unwrap();
    jev.script("secrets", Jev::Noul(0.99));
    jev.script("self", Jev::Noul(0.99));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Approve)).await;
    let sid = session(&r.core, None);
    let res = turn(&r.core, &sid, "say hi", None).await;
    assert!(
        res.awaiting_confirm.is_some(),
        "it waits, as approve says, not for a label"
    );
    until_judged(&r.core.store, 1).await;
    settle().await;
    assert!(notices(&r.core.store).is_empty());
    assert!(posts(&r.core, "jev_notice").is_empty());
}

/// The label notices' own day: the 31st of a day trips their brake (its pause row, keyed apart, its post,
/// and health's word), and the ones after it post nothing; then `risky`'s notice still posts on the same
/// day, lands its event on the ladder as v3's did, and nothing pauses it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_label_notices_brake_is_their_own_and_never_pauses_risky() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.10));
    jev.script("privilege", Jev::Noul(0.97));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Open)).await;
    let c = &r.core;
    flag(c, 31).await;
    until("the labels' pause", || label_pauses(&c.store).len() == 1).await;
    flag(c, 1).await;
    until_judged(&c.store, 32).await;
    settle().await;
    assert_eq!(
        notices(&c.store).len(),
        30,
        "the 31st and after are not posted"
    );
    let p = label_pauses(&c.store);
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(
        (p[0].data["rule"].as_str(), p[0].data["short"].as_str()),
        (Some("notices_per_day"), Some("31 label notices today"))
    );
    assert!(
        pauses(&c.store).is_empty(),
        "risky's notices are not paused"
    );
    let said = posts(c, "jev_paused");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0]["text"]
        .as_str()
        .unwrap()
        .contains("Theseus asks for no more labels today"));
    assert!(
        ladder_events(c).is_empty(),
        "no label notice landed on the ladder"
    );
    let h = c.health().judge.unwrap();
    assert!(
        h.notices.starts_with("on; label notices paused until "),
        "{}",
        h.notices
    );
    assert!(
        h.notices.ends_with(": 31 label notices today"),
        "{}",
        h.notices
    );
    // `risky` sure of an open call: its notice posts, with the labels beside it, and lands its event.
    jev.script("risky", Jev::Noul(0.96));
    flag(c, 1).await;
    until("risky's notice", || notices(&c.store).len() == 31).await;
    let last = notices(&c.store).last().unwrap().data.clone();
    assert_eq!(last["for_labels"], false, "{last}");
    assert_eq!(last["rule"], "Jev: 96% risky; labels: privilege 97%");
    until("its event", || ladder_events(c).len() == 1).await;
    assert!(pauses(&c.store).is_empty());
    assert!(
        c.runner.judge.ladder().standing(SECURITY_PACK).rung.acts(),
        "the pack stands live"
    );
}

/// The owner's `noise` on label notices counts toward the labels' day, not `risky`'s: the third trips the
/// label notices' pause alone. A restart reads the day back, each label toward the notice it was given on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn noise_on_label_notices_pauses_them_alone_and_a_restart_keeps_it() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.10));
    jev.script("secrets", Jev::Noul(0.95));
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let server = Arc::new(crate::web::tests::serve().await);
    let core = on_store_at(dir.path(), &jev, &server, work.path(), Posture::Notify);
    flag(&core, 3).await;
    until("3 label notices", || notices(&core.store).len() == 3).await;
    let judged: Vec<String> = notices(&core.store)
        .iter()
        .map(|n| n.data["judgment"].as_str().unwrap().to_string())
        .collect();
    label(&core, &judged[0], "noise").unwrap();
    label(&core, &judged[1], "noise").unwrap();
    assert!(label_pauses(&core.store).is_empty(), "two noise labels");
    label(&core, &judged[2], "noise").unwrap();
    let p = label_pauses(&core.store);
    assert_eq!(p.len(), 1, "the third trips the labels' pause");
    assert_eq!(p[0].data["short"], "3 labeled noise today");
    assert!(pauses(&core.store).is_empty(), "and not risky's");
    // Review round 1 (finding 1): the presses landed nothing on the ladder, so its
    // `noise` rule cannot roll the pack back, and the pack still acts.
    assert!(
        ladder_events(&core).is_empty(),
        "{:?}",
        ladder_events(&core)
    );
    let acts = |c: &crate::rpc::Core| c.runner.judge.ladder().standing(SECURITY_PACK).rung.acts();
    assert!(acts(&core), "the pack still acts");
    // A restart, now with `proc.run` open: the labels' pause is read back, a call
    // told only for its labels posts nothing, and a call `risky` is sure of still
    // gets its notice, with nothing on the ladder rolled back. The judge's sink
    // writes in a window: its three judgments are in the store before the core goes.
    until_judged(&core.store, 3).await;
    drop(core);
    let core = on_store_at(dir.path(), &jev, &server, work.path(), Posture::Open);
    let h = core.health().judge.unwrap();
    assert!(
        h.notices.starts_with("on; label notices paused until "),
        "{}",
        h.notices
    );
    flag(&core, 1).await;
    until_judged(&core.store, 4).await;
    settle().await;
    assert_eq!(
        notices(&core.store).len(),
        3,
        "still paused after a restart"
    );
    assert!(acts(&core), "the pack still acts after a restart");
    let (d, _) = crate::judge::notice::read_day(
        &core.store,
        &core.runner.judge.today(),
        core.runner.judge.brake().now_ms(),
        true,
    )
    .unwrap();
    assert_eq!(
        (d.noise, d.labels.noise, d.labels.notices),
        (0, 3, 3),
        "each toward its own notice"
    );
    jev.script("risky", Jev::Noul(0.96));
    flag(&core, 1).await;
    until("risky's notice", || notices(&core.store).len() == 4).await;
    let last = notices(&core.store).last().unwrap().data.clone();
    assert_eq!(last["for_labels"], false, "{last}");
}

/// The digest counts the calls Jev's labels flagged in its window, by label, at the act bar a notice is sent
/// at: a call whose label only reached its confirm line is not counted, and a window after them counts none.
/// `risky` is at its confirm line, so `concealed` counts as its notice would (issue 105's floor).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_digest_counts_the_calls_the_labels_flagged() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.65));
    jev.script("secrets", Jev::Noul(0.95));
    jev.script("concealed", Jev::Noul(0.93));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let c = &r.core;
    let since = c.store.last_position();
    flag(c, 2).await;
    jev.script("concealed", Jev::Noul(shown_only("concealed")));
    flag(c, 1).await;
    until_judged(&c.store, 3).await;
    settle().await;
    let all = crate::push::WorkScope::default();
    let none = std::collections::HashSet::new();
    let d = c.digest_blocking(since, None, &all, &none, false).unwrap();
    let f = d.flagged.expect("the calls the labels flagged");
    let each: Vec<(&str, u32)> = f
        .labels
        .iter()
        .map(|l| (l.label.as_str(), l.calls))
        .collect();
    assert_eq!(
        (f.calls, each, f.capped),
        (3, vec![("secrets", 3), ("concealed", 2)], false)
    );
    let later = c.store.last_position();
    let after = c.digest_blocking(later, None, &all, &none, false).unwrap();
    assert_eq!(after.flagged, None, "nothing after them");
}
