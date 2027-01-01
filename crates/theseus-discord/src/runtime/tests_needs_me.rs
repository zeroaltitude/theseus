//! "What needs me": the words, and the answer.

use theseus_protocol::needs_reason::NeedsReason;

use super::{answer, words};

fn waits(what: &str) -> NeedsReason {
    serde_json::from_value(serde_json::json!({"what": what, "why": "", "suggest": "Try it again."}))
        .unwrap()
}

#[test]
fn only_the_words_alone_ask_for_the_cards() {
    for yes in [
        "what needs me",
        "What needs me?",
        " needs me ",
        "What\u{2019}s waiting for me?",
    ] {
        assert!(words(yes), "{yes}");
    }
    for no in [
        "what needs me to sign the survey",
        "tell me what needs me",
        "needs",
        "",
    ] {
        assert!(!words(no), "{no}");
    }
}

#[test]
fn the_answer_counts_the_cards_and_lists_what_has_none() {
    assert_eq!(answer(0, &[]), "Nothing waits for you.");
    assert!(answer(5, &[]).starts_with("5 questions wait for you; their cards are below"));
    let said = answer(1, &[waits("The reef's chart failed")]);
    assert!(said.starts_with("1 question waits for you"), "{said}");
    assert!(
        said.ends_with("\n- The reef's chart failed: Try it again."),
        "{said}"
    );
}

#[test]
fn a_failure_is_listed_apart_and_not_counted() {
    let mut failed = waits("The tide table failed");
    failed.failed = true;
    assert_eq!(
        answer(0, &[failed]),
        "Nothing waits for you.\nFailed, and not counted: 1\n- The tide table failed: Try it again."
    );
}
