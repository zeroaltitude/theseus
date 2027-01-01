//! route.v26's checkpoints (`packs/route.v26.checkpoints.cases.toml`): each case is a whole one, in the text a checkpoint
//! sends, and names only models the pack offers; and Fable's own bar, which they are there for.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::judge::settled;
use crate::pack::{by_name, Pack};
use crate::{band::Band, client::Answer};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    pack: String,
    case: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    asked: String,
    /// The models that ran the task, oldest first.
    models: Vec<String>,
    fits: Vec<String>,
    why: String,
    message: String,
}

fn acting() -> Pack {
    (*by_name("route.v26").expect("route.v26 is embedded")).clone()
}

#[test]
fn each_checkpoint_is_whole_and_names_the_packs_own_models() {
    let file: File = toml::from_str(crate::route_cases::CHECKPOINTS).unwrap();
    let pack = acting();
    assert_eq!(file.pack, pack.name());
    let offered: BTreeSet<&str> = (pack.question("model").unwrap().options.iter())
        .map(|o| o.id.as_str())
        .collect();
    let mut ids = BTreeSet::new();
    for c in &file.case {
        assert!(ids.insert(&c.id), "{} twice", c.id);
        assert!(["tuning", "once", "last"].contains(&c.asked.as_str()));
        assert!(!c.why.is_empty() && !c.models.is_empty() && !c.fits.is_empty());
        assert!(
            c.fits.iter().all(|m| offered.contains(m.as_str())),
            "{}",
            c.id
        );
        assert!(c.message.starts_with("Task: "), "{}", c.id);
        for part in ["\nRecent loops:\n", "\nRan by: ", "\nNow: "] {
            assert!(c.message.contains(part), "{}: {part:?}", c.id);
        }
    }
    let fable = file.case.iter().filter(|c| c.fits == ["fable"]).count();
    assert_eq!((file.case.len(), fable), (20, 6));
}

/// What a pick of `option` at `confidence` runs, and whether it is sure.
fn runs(pack: &Pack, option: &str, confidence: f64) -> (String, bool) {
    let q = pack.question("model").unwrap();
    let answer = Answer::Choice {
        choice: option.into(),
        probabilities: vec![(option.into(), confidence)],
        confidence,
    };
    let (band, under) = settled(&answer, q.thresholds, q.no_match.as_ref(), &q.own_bars);
    match band.band {
        Band::Escalate => (under.unwrap(), false),
        _ => (option.into(), true),
    }
}

#[test]
fn a_fable_pick_under_its_own_bar_runs_opus_and_the_others_keep_the_questions_bar() {
    let p = acting();
    for (option, confidence, ran, sure) in [
        ("fable", 0.39, "parent", false),
        ("fable", 0.51, "opus", false),
        ("fable", 0.70, "fable", true),
        ("opus", 0.40, "opus", true),
        ("sonnet", 0.39, "parent", false),
    ] {
        assert_eq!(
            runs(&p, option, confidence),
            (ran.to_string(), sure),
            "{option} at {confidence}"
        );
    }
}

#[test]
fn an_own_bar_lies_above_the_questions_and_names_a_plain_option() {
    let text = (crate::pack::EMBEDDED.iter())
        .find(|(n, _)| *n == "route.v26")
        .unwrap()
        .1;
    let own = r#"confirm = 0.70, under = "opus""#;
    assert!(text.contains(own));
    for bad in [
        r#"confirm = 0.40, under = "opus""#,
        r#"confirm = 1.1, under = "opus""#,
        r#"confirm = 0.70, under = "fable""#,
        r#"confirm = 0.70, under = "nobody""#,
        "confirm = 0.70",
        r#"under = "opus""#,
    ] {
        let e = Pack::parse(&text.replace(own, bad)).expect_err(bad);
        assert_eq!(e.rule, crate::pack::Rule::Thresholds, "{bad}: {e}");
    }
}
