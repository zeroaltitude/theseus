//! The reply's shape (issue 131): read from a route judgment that acts, each answer at its bar; shadow, unsure and
//! unasked answers are no shape. Invented judgments.

use serde_json::json;
use theseus_judge::band::band;
use theseus_judge::client::Answer;
use theseus_judge::judge::AnswerRecord;
use theseus_judge::Judgment;

use super::*;

/// One choice answer at `confidence`, banded at act 0.90 and confirm 0.60.
fn choice(question: &str, choice: &str, options: &[&str], confidence: f64) -> AnswerRecord {
    let answer = Answer::Choice {
        choice: choice.into(),
        probabilities: (options.iter())
            .map(|o| (o.to_string(), if *o == choice { confidence } else { 0.01 }))
            .collect(),
        confidence,
    };
    AnswerRecord {
        question: question.into(),
        def: question.into(),
        about: None,
        band: band(
            &answer,
            theseus_judge::Thresholds {
                act: 0.9,
                confirm: 0.6,
            },
        ),
        no_match: None,
        answer,
    }
}

/// A route.v24 judgment in `mode`, with the model, tools and history answers.
fn judgment(mode: &str, tools: (&str, f64), history: (&str, f64)) -> Judgment {
    let answers = vec![
        choice("model", "gpt_oss", &["haiku", "gpt_oss", "parent"], 0.95),
        choice(TOOLS, tools.0, &[NEEDS_TOOLS, NO_TOOLS, READS], tools.1),
        choice(HISTORY, history.0, &["none", "recent", "much"], history.1),
    ];
    serde_json::from_value(json!({
        "id": "jdg_quick", "pack": "route.v24", "version": 23, "pack_sha256": "00",
        "point": "inbound", "mode": mode, "model": "jev-1.13.0", "answered_by": "jev-1.13.0",
        "model_drift": false,
        "state": {"sha256": "00", "bytes": 2, "tokens": 1, "cap_tokens": 3000, "builder": "inbound",
            "builder_version": 1, "truncated": [], "dropped": []},
        "questions": answers.len(), "answers": answers, "call": null,
        "timing": {"queued_ms": 0, "http_ms": 300, "total_ms": 300},
        "usage": null, "cost_micros": 40, "reserve_micros": 50,
        "outcome": {"outcome": "answered"}, "circuit": null, "rate_limit": {},
        "context": {"session": "ses_quick", "turn": "trn_quick"},
    }))
    .unwrap()
}

#[test]
fn a_live_sure_answer_of_no_tools_and_little_history_is_a_quick_reply() {
    let s = shape_of(&judgment("live", (NO_TOOLS, 0.95), ("recent", 0.92))).unwrap();
    assert_eq!(s.tools, Some(false));
    assert_eq!(s.history, Some(History::Recent));
    assert_eq!(s.quick(), Some(History::Recent));
    let s = shape_of(&judgment("live", (NO_TOOLS, 0.7), ("none", 0.7))).unwrap();
    assert_eq!(s.quick(), Some(History::None), "at the confirm bar it acts");
}

#[test]
fn a_reply_that_needs_tools_or_much_history_is_not_quick() {
    let s = shape_of(&judgment("live", (NEEDS_TOOLS, 0.95), ("none", 0.95))).unwrap();
    assert_eq!((s.tools, s.quick()), (Some(true), None));
    let s = shape_of(&judgment("live", (NO_TOOLS, 0.95), ("much", 0.95))).unwrap();
    assert_eq!((s.history, s.quick()), (Some(History::Much), None));
}

/// route.v24's third answer (issue 132): a reply whose tools only read needs a tool, is never quick, and reads; an
/// unsure `reads` is no answer, so the turn keeps the whole set.
#[test]
fn a_sure_answer_of_reads_is_a_reply_offered_the_read_set() {
    let s = shape_of(&judgment("live", (READS, 0.93), ("none", 0.95))).unwrap();
    assert_eq!(
        (s.tools, s.reads, s.reads(), s.quick()),
        (Some(true), true, true, None)
    );
    let s = shape_of(&judgment("live", (NEEDS_TOOLS, 0.93), ("none", 0.95))).unwrap();
    assert!(!s.reads());
    let s = shape_of(&judgment("live", (READS, 0.4), ("none", 0.95))).unwrap();
    assert_eq!(
        (s.tools, s.reads()),
        (None, false),
        "under the bar: no answer"
    );
    assert_eq!(
        shape_of(&judgment("measured", (READS, 0.99), ("none", 0.99))),
        None
    );
}

#[test]
fn a_measured_or_unsure_answer_changes_nothing() {
    assert_eq!(
        shape_of(&judgment("measured", (NO_TOOLS, 0.99), ("none", 0.99))),
        None
    );
    // Under the confirm bar each answer is none, so neither is quick.
    assert_eq!(
        shape_of(&judgment("live", (NO_TOOLS, 0.4), ("none", 0.4))),
        None
    );
    let half = shape_of(&judgment("live", (NO_TOOLS, 0.95), ("none", 0.4))).unwrap();
    assert_eq!((half.history, half.quick()), (None, None));
    // An unknown option is no answer.
    assert_eq!(
        shape_of(&judgment("live", ("maybe", 0.99), ("some", 0.99))),
        None
    );
}

#[test]
fn a_route_pack_that_asks_neither_is_no_shape() {
    let mut j = judgment("live", (NO_TOOLS, 0.95), ("none", 0.95));
    j.answers.retain(|a| a.question == "model");
    assert_eq!(shape_of(&j), None);
}

/// route.v24's invented shape cases (`packs/route.v24.shape.cases.toml`): Jev answering each case's labels, live and
/// sure, gives the case's `quick`.
#[test]
fn the_shape_cases_labels_give_their_quick() {
    const CASES: &str = include_str!("../../../../theseus-judge/packs/route.v24.shape.cases.toml");
    let file: toml::Table = toml::from_str(CASES).unwrap();
    let cases = file["case"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for c in cases {
        let s = |k: &str| c[k].as_str().unwrap().to_string();
        let j = judgment("live", (&s("tools"), 0.95), (&s("history"), 0.95));
        let quick = shape_of(&j).and_then(|sh| sh.quick()).is_some();
        assert_eq!(quick, c["quick"].as_bool().unwrap(), "{}", s("id"));
        // A `reads` label (issue 132) is a reply offered the read set alone, and never a quick one.
        let reads = shape_of(&j).is_some_and(|sh| sh.reads());
        assert_eq!(reads, s("tools") == READS, "{}", s("id"));
    }
}
