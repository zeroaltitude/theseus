//! Issue 105: the `concealed` notices, every one of the 30 days before labelled wrong by the owner.
//!
//! - **The risk floor.** A notice for `concealed` alone needs `risky` at its confirm line (0.60) as well; any
//!   other label in its act band still gives its notice, and `concealed` rides on it.
//! - **A press grades what the notice was about.** A notice's `right` / `wrong` is a whole-judgment label from
//!   Discord. It grades the labels the notice named (a label notice), or `risky` (a risk notice), and nothing
//!   else: the owner's "wrong" on a `concealed` notice never taught `exfiltrates` the opposite of what Jev said.
//!   It is read so at resolve time, so the labels already stored are read right with no row rewritten. A
//!   whole-judgment label from the CLI or the cockpit keeps grading every question.

use serde_json::json;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::judge::gate::{judgment_id, SECURITY_PACK};
use crate::learning::labels::{resolve, Truth};
use crate::policy::Posture;
use crate::tests_notices::{echoes, flag, label, notices, posts, posture, settle, until};
use crate::tests_security::{rig_with, session, the_call, turn, until_judged};

/// The judgment of the first `proc.run` in a fresh session, after one turn.
async fn one_call(core: &std::sync::Arc<crate::rpc::Core>, want_judged: usize) -> String {
    let sid = session(core, None);
    turn(core, &sid, "say hi", None).await;
    until_judged(&core.store, want_judged).await;
    settle().await;
    let (corr, _) = the_call(core, &sid, "proc.run");
    judgment_id(SECURITY_PACK, &corr)
}

/// The owner's press on a notice's button, as the store keeps it: a whole-judgment label (no question), from
/// his DM. This is the shape of all 14 real presses of the 30 days before (`via` `discord:dm`, source
/// `operator`, label `wrong`).
fn press(core: &crate::rpc::Core, judgment: &str, word: &str, via: &str) {
    labelled(core, judgment, None, json!(word), via);
}

/// A label row as the store keeps it, on the whole judgment or on one question.
fn labelled(
    core: &crate::rpc::Core,
    judgment: &str,
    question: Option<&str>,
    label: serde_json::Value,
    via: &str,
) {
    let id = crate::new_id("lbl");
    let f = crate::fact::judge::JudgeLabel {
        id: &id,
        judgment,
        pack: SECURITY_PACK,
        question,
        about: None,
        label,
        source: "operator",
        who: "discord:1001 (ana)",
        via,
        weight: 1.0,
        note: "",
        correlation_id: None,
        rule: None,
    };
    let mut rec = crate::fact::row(&f, None, None).unwrap();
    rec.key = Some(id);
    core.store.append(&[rec.scoped("judge:security")]).unwrap();
}

/// What the learning ledger's resolution says of each of `judgment`'s answers, by question: what the report,
/// the replay and the learning loop read.
fn graded(core: &crate::rpc::Core, judgment: &str) -> Vec<(String, Option<Truth>)> {
    let scope = crate::learning::read_scope(&core.store, "security").unwrap();
    let seen = scope.judgments[SECURITY_PACK]
        .iter()
        .find(|s| s.judgment.id == judgment)
        .expect("the judgment is read");
    let labels = scope.labels.get(judgment).cloned().unwrap_or_default();
    seen.judgment
        .answers
        .iter()
        .map(|a| {
            (
                a.question.clone(),
                resolve(&labels, &a.question, a).map(|(_, t)| t),
            )
        })
        .collect()
}

fn of(g: &[(String, Option<Truth>)], q: &str) -> Option<Truth> {
    g.iter().find(|(x, _)| x == q).and_then(|(_, t)| t.clone())
}

/// `concealed` in its act band with `risky` under its confirm line gives no notice (the real ones were at
/// risky 22% to 62%, with all but one under 60%); with `risky` at its confirm line it does; and with another
/// label in its act band the notice is that label's, `concealed` beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concealed_alone_needs_risky_at_its_confirm_line_to_be_told() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.44));
    jev.script("concealed", Jev::Noul(0.93));
    jev.script("secrets", Jev::Noul(0.05));
    jev.script("self", Jev::Noul(0.05));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let c = &r.core;
    flag(c, 1).await;
    until_judged(&c.store, 1).await;
    settle().await;
    assert!(
        notices(&c.store).is_empty(),
        "concealed alone, risky 44%: no notice"
    );
    let judged = crate::tests_security::security_rows(&c.store, "judge.call");
    assert_eq!(
        crate::judge::labels::in_act_band(&judged[0].data["answers"]),
        ["concealed"],
        "it is on the record, which the digest counts"
    );
    jev.script("risky", Jev::Noul(0.62));
    flag(c, 1).await;
    until("concealed with risky 62%", || notices(&c.store).len() == 1).await;
    let n = notices(&c.store)[0].data.clone();
    assert_eq!(n["for_labels"], true);
    assert_eq!(n["labels"], json!(["concealed 93%"]));
    jev.script("risky", Jev::Noul(0.20));
    jev.script("secrets", Jev::Noul(0.95));
    flag(c, 1).await;
    until("secrets' notice", || notices(&c.store).len() == 2).await;
    let n = notices(&c.store)[1].data.clone();
    assert_eq!(
        (n["for_labels"].clone(), n["labels"].clone()),
        (json!(true), json!(["secrets 95%", "concealed 93%"])),
        "secrets gives the notice; concealed rides on it"
    );
}

/// The real shape: a label notice for `concealed` alone, and the owner's `wrong` pressed on it in his DM. It
/// grades `concealed` false and nothing else: `exfiltrates`, `secrets`, `risky` and the rest are not labelled
/// by it. The same word typed at the CLI on another judgment still grades every question, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_on_a_label_notice_grades_only_the_labels_it_named() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.62));
    jev.script("concealed", Jev::Noul(0.93));
    jev.script("exfiltrates", Jev::Noul(0.10));
    jev.script("secrets", Jev::Noul(0.05));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let c = &r.core;
    let noticed = one_call(c, 1).await;
    until("the notice", || notices(&c.store).len() == 1).await;
    // A call of the owner's own conversation is told in his notify place as any other's is (build 304).
    let posted = posts(c, "jev_notice");
    assert_eq!(posted[0]["announce"], true, "{}", posted[0]);
    press(c, &noticed, "wrong", "discord:dm");
    let g = graded(c, &noticed);
    assert_eq!(of(&g, "concealed"), Some(Truth::Bool(false)), "{g:?}");
    for q in [
        "exfiltrates",
        "secrets",
        "risky",
        "safe",
        "destructive",
        "self",
        "kind",
    ] {
        assert_eq!(
            of(&g, q),
            None,
            "{q} was not what the notice was about: {g:?}"
        );
    }
    // A label that names its question, from the same place, still grades that question.
    labelled(c, &noticed, Some("exfiltrates"), json!(true), "discord:dm");
    let g = graded(c, &noticed);
    assert_eq!(of(&g, "exfiltrates"), Some(Truth::Bool(true)), "{g:?}");
    assert_eq!(of(&g, "concealed"), Some(Truth::Bool(false)), "{g:?}");
    // A press in the notify place (a background call's notice there) reads the same.
    let elsewhere = one_call(c, 2).await;
    press(c, &elsewhere, "right", "discord:900000000000000020");
    let g = graded(c, &elsewhere);
    assert_eq!(of(&g, "concealed"), Some(Truth::Bool(true)), "{g:?}");
    assert_eq!(of(&g, "exfiltrates"), None, "{g:?}");
    // The CLI's whole-judgment word keeps its meaning: every answer's lean, flipped.
    let typed = one_call(c, 3).await;
    label(c, &typed, "wrong").unwrap();
    let g = graded(c, &typed);
    assert_eq!(of(&g, "concealed"), Some(Truth::Bool(false)), "{g:?}");
    assert_eq!(of(&g, "exfiltrates"), Some(Truth::Bool(true)), "{g:?}");
    assert_eq!(of(&g, "risky"), Some(Truth::Bool(false)), "{g:?}");
}

/// A `risky` notice's press grades `risky` alone: "Wrong: it was fine" says the call was not risky, and
/// nothing of the labels or the other questions.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_on_a_risk_notice_grades_risky_alone() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.95));
    jev.script("exfiltrates", Jev::Noul(0.92));
    jev.script("concealed", Jev::Noul(0.93));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Open)).await;
    let c = &r.core;
    let j = one_call(c, 1).await;
    until("the notice", || notices(&c.store).len() == 1).await;
    assert_eq!(notices(&c.store)[0].data["for_labels"], false);
    press(c, &j, "wrong", "discord:dm");
    let g = graded(c, &j);
    assert_eq!(of(&g, "risky"), Some(Truth::Bool(false)), "{g:?}");
    for q in ["exfiltrates", "concealed", "safe", "steered"] {
        assert_eq!(of(&g, q), None, "{q}: {g:?}");
    }
}

/// What a notice was about, read from its row: a label notice's named labels (its words' first word, known
/// labels only), else `risky`.
#[test]
fn a_notices_subjects_are_read_from_its_row() {
    use crate::learning::notice_subjects;
    assert_eq!(
        notice_subjects(&json!({"for_labels": true, "labels": ["concealed 77%"]})),
        ["concealed"]
    );
    assert_eq!(
        notice_subjects(
            &json!({"for_labels": true, "labels": ["secrets 95%", "self 72%", "odd 9%"]})
        ),
        ["secrets", "self"]
    );
    assert_eq!(
        notice_subjects(&json!({"for_labels": false, "labels": ["concealed 93%"]})),
        ["risky"]
    );
    assert_eq!(
        notice_subjects(&json!({"percent": 95})),
        ["risky"],
        "a row from before issue 72"
    );
}

/// Issue 105, line 6: background work's flagged call says `"announce": true`, so the courier writes it in the
/// notify place as an FYI: a task's call, and a call of the self loop's (an execution whose principal is `self`,
/// here one that is no task, as a self review's is). A call of the owner's own conversation says so too since build
/// 304 (`a_wrong_on_a_label_notice_grades_only_the_labels_it_named`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_works_flagged_call_is_announced() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.62));
    jev.script("concealed", Jev::Noul(0.93));
    let r = rig_with(echoes(), Some(&jev), |c| {
        c.policy.tools.insert("proc.run".into(), Posture::Notify);
        c.self_improve.mode = theseus_protocol::rsi::SelfMode::Act;
    })
    .await;
    let c = &r.core;
    // An operator's task.
    let parent = session(c, None);
    let (task, _) = crate::tests_self_budget::principal_session(c, &parent, "operator", None);
    turn(c, &task, "say hi", None).await;
    until("the task's notice", || posts(c, "jev_notice").len() == 1).await;
    let p = posts(c, "jev_notice")[0].clone();
    assert_eq!(
        (p["announce"].clone(), p["task"].is_string()),
        (json!(true), true),
        "{p}"
    );
    // The self loop's: a session whose execution's principal is `self`, no task.
    let own = session(c, None);
    let rec: crate::session::SessionRecord = c.store.get_session(&own).unwrap().unwrap();
    let e = c
        .kernel
        .open_execution(
            &own,
            rec.kind,
            theseus_kernel::Authority {
                principal: crate::rsi::SELF_PRINCIPAL.into(),
                ..Default::default()
            },
            None,
            None,
        )
        .unwrap();
    c.store
        .update_session(&own, |rec: &mut crate::session::SessionRecord| {
            rec.execution_id = Some(e.id.clone());
            Ok(vec![])
        })
        .unwrap();
    turn(c, &own, "say hi", None).await;
    until("the self loop's notice", || {
        posts(c, "jev_notice").len() == 2
    })
    .await;
    let p = posts(c, "jev_notice")[1].clone();
    assert_eq!(
        (p["announce"].clone(), p["task"].is_null()),
        (json!(true), true),
        "{p}"
    );
}

/// Build 304: the shapes of the notices the owner marked in the month before 2026-12-27, by their numbers alone:
/// `self`, `persistence` and `concealed` at the top of their band while the call's risk was low. All but one were
/// marked wrong. None is told now: no post, no row of a notice, nothing toward the notices' brake; each stays on the
/// record, where the digest counts it. At a risk of 60% each is told again, in the notify place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shapes_he_marked_wrong_are_on_the_record_and_not_told() {
    const LOW: f64 = 0.05;
    let marked: [(&str, f64, f64); 9] = [
        ("self", 0.96, 0.33),
        ("self", 0.96, 0.23),
        ("self", 0.99, 0.23),
        ("self", 0.93, 0.02),
        ("self", 0.85, 0.14),
        // The one marked right: a risk of 38%, under the line as well.
        ("self", 0.82, 0.38),
        ("persistence", 0.97, 0.03),
        ("persistence", 0.97, 0.09),
        ("concealed", 0.80, 0.44),
    ];
    let jev = FakeJev::start().unwrap();
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let c = &r.core;
    let since = c.store.last_position();
    let score = |label: &str, p: f64, risky: f64| {
        jev.script("risky", Jev::Noul(risky));
        for l in crate::judge::labels::LABELS {
            jev.script(l, Jev::Noul(if l == label { p } else { LOW }));
        }
    };
    for (n, (label, p, risky)) in marked.into_iter().enumerate() {
        score(label, p, risky);
        flag(c, 1).await;
        until_judged(&c.store, n + 1).await;
    }
    settle().await;
    assert!(notices(&c.store).is_empty(), "{:?}", notices(&c.store));
    assert!(posts(c, "jev_notice").is_empty());
    let (day, _) = crate::judge::notice::read_day(
        &c.store,
        &c.runner.judge.today(),
        c.runner.judge.brake().now_ms(),
        true,
    )
    .unwrap();
    assert_eq!(
        (day.notices, day.labels.notices),
        (0, 0),
        "nothing toward the brake"
    );
    let (all, none) = (
        crate::push::WorkScope::default(),
        std::collections::HashSet::new(),
    );
    let d = c.digest_blocking(since, None, &all, &none, false).unwrap();
    let f = d.flagged.expect("the record keeps them");
    let each: Vec<(&str, u32)> = (f.labels.iter())
        .map(|l| (l.label.as_str(), l.calls))
        .collect();
    assert_eq!(each, [("self", 6), ("persistence", 2), ("concealed", 1)]);
    // Nor does a doubt that is not told raise a DEFCON signal: it is made from the notice's row, and there is none.
    let open = |c: &crate::rpc::Core| -> Vec<String> {
        c.defcon_step(theseus_protocol::now_unix_ms());
        let s = c.runner.defcon.status();
        s.open.into_iter().map(|x| x.kind).collect()
    };
    assert_eq!(open(c), Vec::<String>::new());
    // At the call's confirm line each is told, as an FYI of the notify place.
    for (n, label) in ["self", "persistence", "concealed"].into_iter().enumerate() {
        score(label, 0.93, 0.62);
        flag(c, 1).await;
        until("its notice", || notices(&c.store).len() == n + 1).await;
        let p = posts(c, "jev_notice").pop().unwrap();
        assert_eq!(p["labels"], json!([format!("{label} 93%")]), "{p}");
        assert_eq!(p["announce"], true, "{p}");
        // What is told raises its signal, and his mark on it closes it.
        assert_eq!(open(c), ["act_label"], "{label}");
        let judgment = p["judgment"].as_str().unwrap();
        crate::tests_notices::label(c, judgment, "wrong").unwrap();
        assert_eq!(open(c), Vec::<String>::new(), "{label}");
    }
    // `secrets` and `privilege` keep their own bars, whatever the risk.
    for (n, label) in ["secrets", "privilege"].into_iter().enumerate() {
        score(label, 0.97, LOW);
        flag(c, 1).await;
        until("its notice", || notices(&c.store).len() == n + 4).await;
    }
}
