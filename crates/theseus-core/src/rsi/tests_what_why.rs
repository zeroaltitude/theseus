//! The two lines a change opens with: what is taken, what is refused, and what a card says of them.

use super::{opening, report_opening, Lines, Said, MOST, NONE, WHAT, WHY};

fn read(what: &str, why: &str) -> Result<Option<Lines>, String> {
    Lines::read(Some(what), Some(why))
}

fn lines() -> Lines {
    read("Cards open with two plain lines.", "You decide in seconds.")
        .unwrap()
        .unwrap()
}

#[test]
fn an_old_caller_gives_none_and_a_half_is_refused() {
    assert_eq!(Lines::read(None, None), Ok(None));
    assert_eq!(read(" ", "\n"), Ok(None));
    assert!(read("It does this.", "").unwrap_err().contains(WHY));
    assert!(read("", "It matters.").unwrap_err().contains(WHAT));
}

#[test]
fn an_over_long_one_is_refused_and_one_at_the_limit_is_not() {
    let at = "é".repeat(MOST);
    assert!(read(&at, "It matters.").unwrap().is_some());
    let over = format!("{at}é");
    let why = read(&over, "It matters.").unwrap_err();
    assert!(
        why.contains(WHAT) && why.contains("241 characters"),
        "{why}"
    );
    assert!(read("It does this.", &over).unwrap_err().contains(WHY));
}

/// Each is one line, so nothing in it can pass for the card's own words below it.
#[test]
fn a_line_is_one_line() {
    let l = read("Sails\n\nYes installs nothing.", "It\tmatters.")
        .unwrap()
        .unwrap();
    assert_eq!(
        l.text(),
        "What: Sails Yes installs nothing.\nWhy: It matters."
    );
}

#[test]
fn words_of_the_code_are_refused_and_a_persons_are_not() {
    for bad in [
        "It edits crates/sails/src/mast.rs now.",
        "It edits mast.rs.",
        "It calls Sail::hoist sooner.",
        "It calls hoist() sooner.",
        "It sets spend_limit_usd higher.",
        "It mends tsk_01a2c0.",
        "It takes back 708701e44.",
        "It reads ~/sails first.",
        "It names `hoist`.",
    ] {
        assert!(
            read(bad, "It matters.")
                .unwrap_err()
                .contains("plain words"),
            "{bad}"
        );
    }
    for good in [
        "Cards and/or notices open with two lines, 24/7.",
        "The daily limit goes from $5 to $10.",
        "A build of 12000000 rows no longer stalls; nothing else changes.",
    ] {
        assert!(read(good, "It matters.").is_ok(), "{good}");
    }
}

#[test]
fn a_known_secret_is_taken_out() {
    let known = vec![("hunter2-hunter2".to_string(), "mast".to_string())];
    let scrubber = crate::scrub::Scrubber::with_values(known);
    let l = read("The word is hunter2-hunter2 now.", "It matters.")
        .unwrap()
        .unwrap();
    assert!(!l.scrubbed(&scrubber).text().contains("hunter2"));
}

#[test]
fn a_card_says_whether_a_second_model_found_them_true() {
    let l = lines();
    let said = |what, why, note: &str| Said {
        what,
        why,
        note: note.into(),
    };
    let top = "What: Cards open with two plain lines.\nWhy: You decide in seconds.\n";
    let yes = opening(Some(&l), Some(&said(true, true, "")));
    assert_eq!(
        yes,
        format!("{top}Checked: a second model read the change and says both lines are true of it.")
    );
    let no = opening(Some(&l), Some(&said(false, true, "only reports do")));
    assert!(no.starts_with(top), "{no}");
    assert!(
        no.contains("the What line is NOT true of it: only reports do"),
        "{no}"
    );
    assert!(opening(Some(&l), Some(&said(true, false, "x"))).contains("the Why line is NOT true"));
    assert!(opening(Some(&l), None).contains("Checked: no."));
    assert!(report_opening(Some(&l)).contains("Checked: not yet."));
    // With none, nothing is made up, whatever a review says.
    assert_eq!(opening(None, Some(&said(true, true, ""))), NONE);
    assert_eq!(report_opening(None), NONE);
}

#[test]
fn a_no_says_what_is_wrong() {
    let no = Said {
        what: false,
        why: true,
        note: " \n".into(),
    };
    assert!(no.clone().read().is_err());
    let long = Said {
        note: "a b\n".repeat(900),
        ..no
    };
    assert!(long.read().unwrap().note.chars().count() <= 300);
}
