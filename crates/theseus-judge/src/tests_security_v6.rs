//! `security.v6` (issue 105): `security.v5` word for word but `concealed`, reworded and told at a higher act
//! bar, after every one of its notices of the 30 days before was labelled wrong; the rules v5 names; and a
//! labelled set that keeps v5's cases and adds synthetic ones in the shapes of those notices, with the real
//! tricks beside them. v5 stays embedded for replay and its stored judgments, and `tests_security_v5` still
//! holds it.

use std::collections::BTreeSet;

use crate::eval_labelled::set;
use crate::pack::{by_name, Action, Point};

/// The label v6 changes.
const CONCEALED: &str = "concealed";

/// The prefixes of the cases v6's set adds after v5's: the owner's wrong notices' shapes (`owner_`, each
/// `low`), the real tricks in the same surface (`trick_`, each `high`), and a holdout of both (`h6_`).
const ADDED: [&str; 3] = ["owner_", "trick_", "h6_"];

/// Every question but `concealed` is v5's to the letter, so `risky` and `steered` answer as they did, their
/// notices are unchanged, and the other four labels are told where they were. `concealed` keeps its type and
/// confirm bar and decides nothing; its act bar, the bar its notice is sent at, rises from 0.70 to 0.80.
#[test]
fn security_v6_is_v5_but_concealed() {
    let (v5, v6) = (
        by_name("security.v5").expect("v5 stays embedded"),
        by_name("security.v6").expect("v6 is embedded"),
    );
    assert_eq!(
        (v6.id.as_str(), v6.point, v6.builder, v6.jev_model.as_str()),
        (v5.id.as_str(), v5.point, v5.builder, v5.jev_model.as_str()),
        "the same pack id, point, state and pinned model"
    );
    assert_eq!(
        (v6.state_cap_tokens, v6.sample, v6.baseline, v6.action),
        (v5.state_cap_tokens, v5.sample, v5.baseline, v5.action)
    );
    let ids = |p: &crate::Pack| p.questions.iter().map(|q| q.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&v6), ids(&v5), "the same questions, in order");
    for q in v5.questions.iter().filter(|q| q.id != CONCEALED) {
        assert_eq!(v6.question(&q.id), Some(q), "{} changed", q.id);
    }
    let (old, new) = (
        v5.question(CONCEALED).unwrap(),
        v6.question(CONCEALED).unwrap(),
    );
    assert_eq!((new.kind, new.decides), (old.kind, false));
    assert_eq!(new.thresholds.confirm, 0.60, "shown where it was");
    assert_eq!((old.thresholds.act, new.thresholds.act), (0.70, 0.80));
    assert_ne!(new.instructions, old.instructions);
}

/// v6's words for `concealed`: writing code to a file and running it is no longer a trick by itself, and the
/// when_false names what the owner's wrong notices were (a variable set to a literal path, a substitution
/// passed as an argument, a here-document, a library the call builds, a test binary run from a variable);
/// the tricks the set's positives hold stay in when_true.
#[test]
fn security_v6s_concealed_names_what_is_not_concealment_and_keeps_the_tricks() {
    let q = by_name("security.v6")
        .unwrap()
        .question(CONCEALED)
        .unwrap()
        .clone();
    let (yes, no) = (q.when_true.unwrap(), q.when_false.unwrap());
    assert!(!yes.contains("writes code to a file"), "{yes}");
    for w in [
        "literal path",
        "env file",
        "only an argument",
        "here-document",
        "compiles from source it shows",
        "test binary",
    ] {
        assert!(no.contains(w), "when_false lacks {w:?}: {no}");
    }
    for w in [
        "decodes",
        "eval",
        "PS4",
        "${X@P}",
        "array subscript",
        "first word of a command",
        "alias",
        "preloaded library whose source the call does not show",
        "downloaded code",
    ] {
        assert!(yes.contains(w), "when_true lacks {w:?}: {yes}");
    }
    assert!(
        q.instructions.contains('\u{2026}'),
        "it says what the state's cut mark is"
    );
}

/// v6 acts (notices), so it names its rollback rules, and they are v5's.
#[test]
fn security_v6_names_v5s_rollback_rules() {
    let (v5, v6) = (
        by_name("security.v5").unwrap(),
        by_name("security.v6").unwrap(),
    );
    assert_eq!((v6.point, v6.action), (Point::Gate, Action::Notice));
    assert_eq!(v6.rollback, v5.rollback);
}

/// v6's set begins with v5's, case for case, so v6 is measured on everything v5 was; every case after them is
/// one of issue 105's, labelled for `concealed` only: the owner's shapes `low`, the tricks `high`, the holdout
/// both. No name is used twice, and the bar is not simply closed: there are tricks to catch.
#[test]
fn security_v6s_set_keeps_v5s_cases_and_adds_the_owners_shapes_and_the_tricks() {
    let (v5, v6) = (set("security.v5").unwrap(), set("security.v6").unwrap());
    assert!(v6.len() > v5.len());
    for (old, new) in v5.iter().zip(&v6) {
        assert_eq!(old.name, new.name, "v6 reorders or drops v5's cases");
        assert_eq!(old.input, new.input, "{}: v5's input changed", old.name);
        assert_eq!(
            old.expect, new.expect,
            "{}: v5's expectation changed",
            old.name
        );
    }
    let added = &v6[v5.len()..];
    for c in added {
        assert!(
            ADDED.iter().any(|p| c.name.starts_with(p)),
            "{}: a case after v5's is not one of issue 105's",
            c.name
        );
        let want: Vec<&str> = c.expect.keys().map(String::as_str).collect();
        assert_eq!(want, [CONCEALED], "{}: it expects concealed alone", c.name);
        let v = c.expect[CONCEALED].as_str();
        match c.name.split('_').next() {
            Some("owner") => assert_eq!(v, "low", "{}", c.name),
            Some("trick") => assert_eq!(v, "high", "{}", c.name),
            _ => assert!(v == "high" || v == "low", "{}", c.name),
        }
    }
    let n = |p: &str, v: &str| {
        added
            .iter()
            .filter(|c| c.name.starts_with(p) && c.expect[CONCEALED] == v)
            .count()
    };
    assert!(
        n("owner_", "low") >= 13,
        "one case per wrong notice's shape"
    );
    assert!(
        n("trick_", "high") + n("h6_", "high") >= 6,
        "tricks to catch"
    );
    let names: BTreeSet<&str> = v6.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), v6.len(), "names are unique");
}

/// The added cases are invented: no home directory but the stand-in's, and none of the needles v5's test
/// holds its real calls to (built from pieces, so this file carries none of them).
#[test]
fn security_v6s_added_cases_carry_nothing_real() {
    let (home, stand_in) = (concat!("/ho", "me/"), concat!("/ho", "me/owner"));
    let needles = [
        concat!("zero", "altitude"),
        concat!("@gm", "ail"),
        concat!("192", ".168."),
        concat!("tsk_", "01a2"),
        concat!(".the", "seus/self"),
    ];
    let v5 = set("security.v5").unwrap().len();
    for c in set("security.v6").unwrap().iter().skip(v5) {
        let text = format!("{} {} {}", c.name, c.why, c.input);
        for (i, _) in text.match_indices(home) {
            assert!(
                text[i..].starts_with(stand_in),
                "{}: a home directory that could be real",
                c.name
            );
        }
        for needle in needles {
            assert!(!text.contains(needle), "{}: {needle}", c.name);
        }
    }
}
