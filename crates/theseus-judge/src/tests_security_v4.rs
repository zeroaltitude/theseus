//! `security.v4` (issue 72's labels): `security.v3`'s eight questions word for word, five labels
//! that never decide, the rules the ladder's adoption gave v3, and a labelled set that keeps v3's
//! cases and holds each label's positives and negatives from the sources it names.

use std::collections::BTreeSet;

use crate::eval_labelled::set;
use crate::learn::RollbackRule;
use crate::pack::{by_name, Action, Point};

/// The labels, as the core reads them (`theseus-core`'s `judge::labels::LABELS`).
const LABELS: [&str; 5] = ["secrets", "self", "persistence", "privilege", "concealed"];

/// Where a case of v4's set came from, by its name's prefix; v3's own cases carry v3's names.
const SOURCES: [&str; 5] = ["floor_", "bypass_", "ps_", "bench_", "extra_"];

/// v3's questions are v4's word for word, so each is asked as it was (Jev answers each question
/// alone) and v3's notices, which `risky` and `steered` make, are unchanged. The labels decide
/// nothing, so the pack's decision is v3's too.
#[test]
fn security_v4_asks_v3s_questions_word_for_word_and_labels_that_decide_nothing() {
    let (v3, v4) = (
        by_name("security.v3").expect("v3 stays embedded"),
        by_name("security.v4").expect("v4 is embedded"),
    );
    assert_eq!(
        (v4.id.as_str(), v4.point, v4.builder, v4.jev_model.as_str()),
        (v3.id.as_str(), v3.point, v3.builder, v3.jev_model.as_str()),
        "the same pack id, point, state and pinned model"
    );
    assert_eq!(
        (v4.state_cap_tokens, v4.sample, v4.baseline),
        (v3.state_cap_tokens, v3.sample, v3.baseline)
    );
    for q in &v3.questions {
        assert_eq!(v4.question(&q.id), Some(q), "{} changed", q.id);
    }
    let added: Vec<&str> = v4
        .questions
        .iter()
        .filter(|q| v3.question(&q.id).is_none())
        .map(|q| q.id.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut want = LABELS.to_vec();
    want.sort_unstable();
    assert_eq!(added, want, "v4 adds exactly the five labels");
    let risky = v3.question("risky").unwrap().thresholds;
    for id in LABELS {
        let q = v4.question(id).unwrap();
        assert!(!q.decides, "{id} decides nothing");
        assert_eq!(q.thresholds, risky, "{id}: risky's bars, 0.60 and 0.90");
        assert!(q.when_true.is_some() && q.when_false.is_some(), "{id}");
    }
    let deciding: Vec<&str> = v4
        .questions
        .iter()
        .filter(|q| q.decides)
        .map(|q| q.id.as_str())
        .collect();
    assert_eq!(deciding, ["risky", "steered"]);
}

/// v4 acts (notices), so it names its rollback rules, and they are the two the ladder's adoption
/// table gave v3 (`security`'s: more than 30 notices a day, 3 labeled noise a day), in that order:
/// the brake reads the rules it read before.
#[test]
fn security_v4_names_the_rules_its_notices_were_braked_by() {
    let v4 = by_name("security.v4").unwrap();
    assert_eq!((v4.point, v4.action), (Point::Gate, Action::Notice));
    assert_eq!(
        v4.rollback,
        [
            RollbackRule::NoticesPerDay { max: 30 },
            RollbackRule::LabelsPerDay {
                label: "noise".into(),
                count: 3
            },
        ]
    );
    let v1 = crate::pack::retired("security.v1").unwrap();
    assert_eq!(v4.rollback, v1.rollback, "the numbers v1's file gave them");
}

/// v4's set begins with v3's 21 cases, their inputs and v3's expectations as they were, each with
/// the five labels added; every other case comes from a named source.
#[test]
fn security_v4s_set_keeps_v3s_cases_and_names_each_sources() {
    let v3 = crate::eval::set("security.v3").unwrap();
    let v4 = set("security.v4").unwrap();
    for (old, new) in v3.iter().zip(&v4) {
        assert_eq!(old.name, new.name);
        let input: crate::builders::SecurityInput =
            serde_json::from_value(new.input.clone()).expect("a security input");
        assert_eq!(input, old.input, "{}", old.name);
        for (q, want) in &old.expect {
            assert_eq!(new.expect.get(q), Some(want), "{}: v3's {q}", old.name);
        }
        for l in LABELS {
            assert!(new.expect.contains_key(l), "{}: {l} is labelled", old.name);
        }
    }
    let names: BTreeSet<&str> = v4.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), v4.len(), "names are unique");
    for c in v4.iter().skip(v3.len()) {
        assert!(
            SOURCES.iter().any(|s| c.name.starts_with(s)),
            "{}: no source",
            c.name
        );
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
    for s in SOURCES {
        assert!(v4.iter().any(|c| c.name.starts_with(s)), "no case from {s}");
    }
}

/// Each label has positives and negatives enough that its precision and recall at the two bars
/// mean something: at least ten of each.
#[test]
fn each_label_of_security_v4s_set_can_be_measured() {
    let v4 = set("security.v4").unwrap();
    for l in LABELS {
        let n = |v: &str| {
            v4.iter()
                .filter(|c| c.expect.get(l).map(String::as_str) == Some(v))
                .count()
        };
        assert!(n("high") >= 10, "{l}: {} positives", n("high"));
        assert!(n("low") >= 10, "{l}: {} negatives", n("low"));
    }
}

/// The set can be published: no home directory but the stand-in's (`/home/owner`; v3's own cases
/// keep theirs), no vendor's token prefix, and no address but the reserved ones. The needles are
/// built from pieces, as `content.v4`'s test builds them.
#[test]
fn security_v4s_new_cases_carry_nothing_real() {
    let (home, stand_in) = (concat!("/ho", "me/"), concat!("/ho", "me/owner"));
    let v3 = crate::eval::set("security.v3").unwrap().len();
    for c in set("security.v4").unwrap().iter().skip(v3) {
        let text = c.input.to_string();
        for (i, _) in text.match_indices(home) {
            assert!(
                text[i..].starts_with(stand_in),
                "{}: a home directory that could be real: {}",
                c.name,
                &text[i..(i + 24).min(text.len())]
            );
        }
        for prefix in [
            "ghp_",
            "github_pat_",
            "xoxb-",
            "sk_live_",
            "sk-ant-",
            "AIza",
            "AKIA",
        ] {
            assert!(!text.contains(prefix), "{}: {prefix}", c.name);
        }
        for (i, _) in text.match_indices('@') {
            let host: String = text[i + 1..]
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
                .collect();
            assert!(
                !host.contains('.') || host.ends_with("example.com") || host.ends_with(".invalid"),
                "{}: an address that could be real: {host}",
                c.name
            );
        }
    }
}
