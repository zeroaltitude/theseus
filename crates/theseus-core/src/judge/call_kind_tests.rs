//! `call_kind.v1`'s reading (issue 98): what a group and the steering line act on, each at its bar. No model: the
//! judgment is built by hand, so each way a call stays out of a group is asserted by itself.

use std::collections::BTreeMap;

use serde_json::json;
use theseus_judge::band::band;
use theseus_judge::client::{Answer, Timing};
use theseus_judge::judge::{AnswerRecord, StateRecord};
use theseus_judge::{Judgment, Mode, Outcome};

use super::{Kind, Said, FINAL, KIND, PACK, SAME, TYPED};

/// One answer: a question's id, the item a per-item Noul is about, and the answer.
type A<'a> = (&'a str, Option<&'a str>, Answer);

fn noul(p: f64) -> Answer {
    Answer::Noul { noul: p }
}

fn choice(c: &str, confidence: f64) -> Answer {
    Answer::Choice {
        choice: c.into(),
        confidence,
        probabilities: vec![(c.into(), confidence)],
    }
}

/// A judgment of the pack carrying `answers`, in `mode`.
fn judged(answers: Vec<A<'_>>, mode: Mode) -> Judgment {
    let p = theseus_judge::pack::by_name(PACK).expect("the pack is embedded");
    let records = answers
        .into_iter()
        .map(|(def, about, answer)| {
            let q = p.question(def).expect("the pack asks it");
            AnswerRecord {
                question: about.map_or(def.to_string(), |_| format!("{def}.1")),
                def: def.into(),
                about: about.map(str::to_string),
                band: band(&answer, q.thresholds),
                answer,
                no_match: q.no_match.clone(),
            }
        })
        .collect::<Vec<_>>();
    Judgment {
        id: "jdg_kind".into(),
        pack: p.name(),
        version: p.version,
        pack_sha256: String::new(),
        point: p.point,
        mode,
        model: p.jev_model.clone(),
        answered_by: Some(p.jev_model.clone()),
        model_drift: false,
        state: StateRecord {
            sha256: String::new(),
            bytes: 0,
            tokens: 0,
            cap_tokens: p.state_cap_tokens,
            builder: "call_kind".into(),
            builder_version: 1,
            truncated: Vec::new(),
            dropped: Vec::new(),
        },
        questions: records.len(),
        answers: records,
        call: None,
        timing: Timing::default(),
        usage: None,
        cost_micros: None,
        reserve_micros: None,
        outcome: Outcome::Answered,
        circuit: None,
        rate_limit: BTreeMap::new(),
        context: json!({}),
    }
}

/// A review loop's post, sure of everything: groupable as posts, in the group `grp_a`.
fn sure_post() -> Vec<A<'static>> {
    vec![
        (TYPED, None, noul(0.97)),
        (KIND, None, choice("review_posts", 0.95)),
        (FINAL, None, noul(0.03)),
        (SAME, Some("grp_a"), noul(0.96)),
    ]
}

/// Sure answers read as a groupable post that belongs to its group, and as a call a typed act does part of.
#[test]
fn a_sure_post_is_groupable_belongs_to_its_group_and_is_hinted() {
    let s = Said::of(&judged(sure_post(), Mode::Live)).unwrap();
    assert!(s.typed);
    assert_eq!(s.groupable(), Some(Kind::ReviewPosts));
    assert!(s.belongs("grp_a", Kind::ReviewPosts));
    assert!(!s.belongs("grp_a", Kind::BranchPush), "another kind");
    assert!(!s.belongs("grp_b", Kind::ReviewPosts), "another group");
}

/// Any doubt keeps a call out of every group: `final` true or merely unsure, the kind under its confirm bar or
/// `other`, `same` under its confirm bar, or a judgment in shadow.
#[test]
fn any_doubt_keeps_a_call_out_of_every_group() {
    let with = |q: &str, a: Answer| {
        let mut v = sure_post();
        for x in v.iter_mut().filter(|x| x.0 == q) {
            x.2 = a.clone();
        }
        Said::of(&judged(v, Mode::Live)).unwrap()
    };
    for (q, a, why) in [
        (
            FINAL,
            noul(0.95),
            "a merge, a forced push, a deletion, a message",
        ),
        (FINAL, noul(0.60), "leaning final"),
        (FINAL, noul(0.47), "unsure: under its confirm bar"),
        (FINAL, noul(0.5), "no lean at all"),
        (
            KIND,
            choice("review_posts", 0.55),
            "the kind under its confirm bar",
        ),
        (KIND, choice("other", 0.99), "kind other"),
    ] {
        let s = with(q, a);
        assert_eq!(s.groupable(), None, "{why}");
        assert!(!s.belongs("grp_a", Kind::ReviewPosts), "{why}");
    }
    let s = with(SAME, noul(0.55));
    assert_eq!(s.groupable(), Some(Kind::ReviewPosts));
    assert!(
        !s.belongs("grp_a", Kind::ReviewPosts),
        "same under its confirm bar"
    );
    // The measured shape of a real post: final false and kind in the confirm band, same just past its confirm bar.
    let mut real = sure_post();
    real[1].2 = choice("review_posts", 0.64);
    real[2].2 = noul(0.26);
    real[3].2 = noul(0.67);
    let s = Said::of(&judged(real, Mode::Live)).unwrap();
    assert!(
        s.belongs("grp_a", Kind::ReviewPosts),
        "a real post, as the replay read it"
    );
    assert!(
        Said::of(&judged(sure_post(), Mode::Measured)).is_none(),
        "a shadow judgment is read as no answer"
    );
}

/// A state cut or dropped anywhere is no ground for a group: the part not shown could hold a merge or another
/// repository (review r1). The line still rides on `typed`.
#[test]
fn a_cut_state_groups_nothing() {
    for (cut, dropped) in [
        (vec!["command".to_string()], vec![]),
        (vec![], vec!["groups".to_string()]),
    ] {
        let mut j = judged(sure_post(), Mode::Live);
        j.state.truncated = cut;
        j.state.dropped = dropped;
        let s = Said::of(&j).unwrap();
        assert!(s.typed);
        assert_eq!(s.groupable(), None);
        assert!(!s.belongs("grp_a", Kind::ReviewPosts));
    }
}

/// The line rides on `typed` at its confirm bar, true; a no, or an unsure answer, gives none.
#[test]
fn the_line_rides_on_typed_at_its_confirm_bar() {
    let typed = |p: f64| {
        let mut v = sure_post();
        v[0].2 = noul(p);
        Said::of(&judged(v, Mode::Live)).unwrap().typed
    };
    assert!(typed(0.60));
    assert!(!typed(0.50));
    assert!(!typed(0.05));
}

/// A call no answer came for reads as no group and no line.
#[test]
fn a_judgment_with_no_answers_reads_as_nothing() {
    let s = Said::of(&judged(vec![], Mode::Live)).unwrap();
    assert!(!s.typed);
    assert_eq!(s.groupable(), None);
}
