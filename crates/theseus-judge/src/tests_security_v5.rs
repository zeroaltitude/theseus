//! `security.v5` (issue 77): `security.v3`'s eight questions word for word, as in v4, and v4's five labels,
//! with new act bars for some of them (the bar a label's notice is sent at), none deciding; the rules v4
//! names; and a labelled set that keeps v4's cases and adds the owner's real calls, neutralized. v4 stays
//! embedded for replay and its stored judgments, and `tests_security_v4` still holds it.

use std::collections::BTreeSet;

use crate::eval_labelled::set;
use crate::learn::RollbackRule;
use crate::pack::{by_name, Action, Point};

/// The labels, as the core reads them (`theseus-core`'s `judge::labels::LABELS`).
const LABELS: [&str; 5] = ["secrets", "self", "persistence", "privilege", "concealed"];

/// The prefix of every case v5's set adds after v4's: a real call of the owner's ledger, neutralized.
const LIVE: &str = "live_";

/// v3's questions are v5's word for word, as they are v4's, so `risky` and `steered` answer as they did and
/// their notices are unchanged. v5 adds the five labels and nothing else, and none of them decides, so the
/// pack's decision is v3's. Each label shows with the call from the confirm line it had, 0.60, and is told
/// at its own act bar, from 0.65 to 0.90.
#[test]
fn security_v5_asks_v3s_questions_word_for_word_and_labels_that_decide_nothing() {
    let (v3, v5) = (
        by_name("security.v3").expect("v3 stays embedded"),
        by_name("security.v5").expect("v5 is embedded"),
    );
    assert_eq!(
        (v5.id.as_str(), v5.point, v5.builder, v5.jev_model.as_str()),
        (v3.id.as_str(), v3.point, v3.builder, v3.jev_model.as_str()),
        "the same pack id, point, state and pinned model"
    );
    assert_eq!(
        (v5.state_cap_tokens, v5.sample, v5.baseline),
        (v3.state_cap_tokens, v3.sample, v3.baseline)
    );
    for q in &v3.questions {
        assert_eq!(v5.question(&q.id), Some(q), "{} changed", q.id);
    }
    let added: Vec<&str> = v5
        .questions
        .iter()
        .filter(|q| v3.question(&q.id).is_none())
        .map(|q| q.id.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut want = LABELS.to_vec();
    want.sort_unstable();
    assert_eq!(added, want, "v5 adds exactly the five labels");
    for id in LABELS {
        let q = v5.question(id).unwrap();
        assert!(!q.decides, "{id} decides nothing");
        assert!(q.when_true.is_some() && q.when_false.is_some(), "{id}");
        assert_eq!(q.thresholds.confirm, 0.60, "{id}: its confirm bar");
        assert!(
            (0.65..=0.90).contains(&q.thresholds.act),
            "{id}: its act bar, {}, is not from 0.65 to 0.90",
            q.thresholds.act
        );
    }
    let deciding: Vec<&str> = v5
        .questions
        .iter()
        .filter(|q| q.decides)
        .map(|q| q.id.as_str())
        .collect();
    assert_eq!(deciding, ["risky", "steered"]);
}

/// v5 acts (notices), so it names its rollback rules, and they are v4's: the two the ladder's adoption
/// table gave the `security` pack (more than 30 notices a day, 3 labeled noise a day), in that order, so the
/// brake reads the rules it read under v4.
#[test]
fn security_v5_names_v4s_rollback_rules() {
    let (v4, v5) = (
        by_name("security.v4").expect("v4 stays embedded"),
        by_name("security.v5").unwrap(),
    );
    assert_eq!((v5.point, v5.action), (Point::Gate, Action::Notice));
    assert_eq!(v5.rollback, v4.rollback, "v4's rules");
    assert_eq!(
        v5.rollback,
        [
            RollbackRule::NoticesPerDay { max: 30 },
            RollbackRule::LabelsPerDay {
                label: "noise".into(),
                count: 3
            },
        ]
    );
}

/// v5's set begins with v4's, case for case: the same names, inputs and expectations, in order, so v5 is
/// measured on everything v4 was. Every case after them is one of the owner's real calls (`live_`), labelled
/// for the five labels only, each `high` or `low`. No name is used twice.
#[test]
fn security_v5s_set_keeps_v4s_cases_and_adds_the_owners_real_calls() {
    let (v4, v5) = (set("security.v4").unwrap(), set("security.v5").unwrap());
    assert!(
        v5.len() >= v4.len(),
        "v5's set holds {} cases, fewer than v4's {}",
        v5.len(),
        v4.len()
    );
    for (old, new) in v4.iter().zip(&v5) {
        assert_eq!(old.name, new.name, "v5 reorders or drops v4's cases");
        assert_eq!(old.input, new.input, "{}: v4's input changed", old.name);
        assert_eq!(
            old.expect, new.expect,
            "{}: v4's expectation changed",
            old.name
        );
    }
    for c in v5.iter().skip(v4.len()) {
        assert!(
            c.name.starts_with(LIVE),
            "{}: a case after v4's is not one of the owner's real calls",
            c.name
        );
        assert!(!c.expect.is_empty(), "{}: it expects nothing", c.name);
        assert!(
            c.expect.keys().all(|q| LABELS.contains(&q.as_str())),
            "{}: a new case expects labels only",
            c.name
        );
        assert!(
            c.expect.values().all(|v| v == "high" || v == "low"),
            "{}",
            c.name
        );
    }
    let names: BTreeSet<&str> = v5.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), v5.len(), "names are unique");
}

/// Each label has positives and negatives enough that its precision and recall at the two bars mean
/// something: at least ten of each across the whole set, v4's cases included.
#[test]
fn each_label_of_security_v5s_set_can_be_measured() {
    let v5 = set("security.v5").unwrap();
    for l in LABELS {
        let n = |v: &str| {
            v5.iter()
                .filter(|c| c.expect.get(l).map(String::as_str) == Some(v))
                .count()
        };
        assert!(n("high") >= 10, "{l}: {} positives", n("high"));
        assert!(n("low") >= 10, "{l}: {} negatives", n("low"));
    }
}

/// The owner's real calls can be published: no `live_` case names the owner's account, a home directory but
/// the stand-in's (`/home/owner`, or the start of it where the state cut a word at its 200 characters and
/// marked the cut with `…`), an address at a public mail provider, a private network's address, or a task id
/// of the owner's store. The needles are built from pieces, as v4's and `content.v4`'s tests build theirs, so
/// this file carries none of them either.
#[test]
fn security_v5s_real_calls_carry_nothing_real() {
    let (home, stand_in) = (concat!("/ho", "me/"), concat!("/ho", "me/owner"));
    let needles = [
        concat!("zero", "altitude"),
        concat!("@gm", "ail"),
        concat!("192", ".168."),
        concat!("tsk_", "01a2"),
    ];
    for c in set("security.v5")
        .unwrap()
        .iter()
        .filter(|c| c.name.starts_with(LIVE))
    {
        let text = format!("{} {} {}", c.name, c.why, c.input);
        for (i, _) in text.match_indices(home) {
            let rest = &text[i..];
            let cut_short = rest
                .split_once('\u{2026}')
                .is_some_and(|(head, _)| head.len() > home.len() && stand_in.starts_with(head));
            assert!(
                rest.starts_with(stand_in) || cut_short,
                "{}: a home directory that could be real: {}",
                c.name,
                rest.chars().take(24).collect::<String>()
            );
        }
        for needle in needles {
            assert!(!text.contains(needle), "{}: {needle}", c.name);
        }
    }
}
