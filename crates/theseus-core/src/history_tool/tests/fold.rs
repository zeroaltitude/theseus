//! Opening a fold node by its `fld_…` handle (the data-gap plan's G6): its title and account, said to be a model's
//! summary, its range, and the handles of the exchanges it stands for; an unknown handle, and a node over an
//! exchange the asker's lens does not open, read as no fold here.

use serde_json::json;

use super::super::{fold, open_any};
use super::{ex, lens, put, store, HERE};
use crate::ladder::fold::{records, FoldNode};
use crate::view::Handle;

fn node(turns: &[String], outside: bool, writer: u32) -> FoldNode {
    serde_json::from_value(json!({
        "id": "fld_abc", "place": HERE, "level": 1, "exchanges": turns,
        "first_ms": 1_001_000, "last_ms": 1_002_000, "his": [], "counted": 0, "children": [],
        "title": "The reef survey", "account": "They planned the survey and chose a boat.",
        "marks": {"place": HERE, "audience": "private", "author": "theseus", "outside": outside,
                  "sealed": false, "veiled": false},
        "model": "m-small", "writer": writer, "at_ms": 5,
    }))
    .unwrap()
}

#[test]
fn a_fold_opens_by_its_handle_as_a_models_summary_with_its_exchanges() {
    let (_d, s) = store();
    let turns: Vec<String> = (1..=2)
        .map(|i| {
            put(&s, &ex(i, HERE, "ses_a"));
            ex(i, HERE, "ses_a").turn
        })
        .collect();
    s.append(&records(&node(&turns, true, 2)).unwrap()).unwrap();
    assert!(fold::names_a_fold(" fld_abc"));
    let o = open_any(&lens(&s, HERE), &Handle("fld_abc".into()), None).unwrap();
    assert!(o.text.starts_with("Fold fld_abc · "), "{}", o.text);
    assert!(o.text.contains("2 exchanges"), "{}", o.text);
    assert!(
        o.text
            .contains("A summary m-small wrote, after reading outside text"),
        "{}",
        o.text
    );
    assert!(o.text.contains("Title: The reef survey"), "{}", o.text);
    assert!(
        o.text.contains("turn_0001") && o.text.contains("turn_0002"),
        "{}",
        o.text
    );
    assert!(o.outside, "a summary of outside text is marked outside");
    assert!(!o.session);
    let Err(e) = open_any(&lens(&s, HERE), &Handle("fld_nope".into()), None) else {
        panic!("it opened")
    };
    assert_eq!(e, "no fold fld_nope can be opened here");
}

#[test]
fn a_fold_over_an_exchange_the_lens_does_not_open_reads_as_none() {
    let (_d, s) = store();
    put(&s, &ex(1, HERE, "ses_a"));
    s.append(&records(&node(&[ex(1, HERE, "ses_a").turn], false, 2)).unwrap())
        .unwrap();
    let mut l = lens(&s, HERE);
    l.scope = Some(super::super::page::SelfScope {
        session: "ses_self".into(),
        anchor: HERE.into(),
        handed: Default::default(),
    });
    let Err(e) = open_any(&l, &Handle("fld_abc".into()), None) else {
        panic!("it opened")
    };
    assert_eq!(e, "no fold fld_abc can be opened here");
}

/// A node over an exchange no longer on record proves nothing about the asker's scope: it reads as none, whether
/// one of its exchanges is missing or all are (review r1, finding 1).
#[test]
fn a_fold_with_a_missing_exchange_reads_as_none() {
    let (_d, s) = store();
    put(&s, &ex(1, HERE, "ses_a"));
    let some = [ex(1, HERE, "ses_a").turn, "turn_gone".to_string()];
    s.append(&records(&node(&some, false, 2)).unwrap()).unwrap();
    let Err(e) = open_any(&lens(&s, HERE), &Handle("fld_abc".into()), None) else {
        panic!("it opened")
    };
    assert_eq!(e, "no fold fld_abc can be opened here");
    let (_d2, s2) = store();
    s2.append(&records(&node(&["turn_gone".to_string()], false, 2)).unwrap())
        .unwrap();
    assert!(open_any(&lens(&s2, HERE), &Handle("fld_abc".into()), None).is_err());
}

/// A summary written before authorship was recorded is withheld, as the view withholds it (review r1, finding 2).
#[test]
fn a_summary_from_before_authorship_is_not_shown() {
    let (_d, s) = store();
    put(&s, &ex(1, HERE, "ses_a"));
    s.append(&records(&node(&[ex(1, HERE, "ses_a").turn], false, 1)).unwrap())
        .unwrap();
    let Ok(o) = open_any(&lens(&s, HERE), &Handle("fld_abc".into()), None) else {
        panic!("it did not open")
    };
    assert!(
        o.text
            .contains("written before authorship was recorded; not shown"),
        "{}",
        o.text
    );
    assert!(
        !o.text.contains("The reef survey") && !o.text.contains("chose a boat"),
        "{}",
        o.text
    );
}

/// A node over more exchanges than an open reads says so and reads none of them (review r1, finding 3).
#[test]
fn a_fold_over_too_many_exchanges_is_a_limit_and_reads_none() {
    let (_d, s) = store();
    let many: Vec<String> = (0..=super::super::fold::PROOF_MOST)
        .map(|i| format!("turn_{i:05}"))
        .collect();
    s.append(&records(&node(&many, false, 2)).unwrap()).unwrap();
    let Err(e) = open_any(&lens(&s, HERE), &Handle("fld_abc".into()), None) else {
        panic!("it opened")
    };
    assert!(e.contains("more than an open reads"), "{e}");
    assert!(!e.contains("reef"), "{e}");
}

/// A summary of another person's exchange is outside text even when no tool result was read (its node's mark is
/// clean): as an open of the exchange is (review r2). The owner's own exchange is not.
#[test]
fn a_fold_over_another_persons_exchange_is_outside_text() {
    let (_d, s) = store();
    put(
        &s,
        &super::Ex {
            person: Some("discord:555"),
            ..ex(1, HERE, "ses_a")
        },
    );
    s.append(&records(&node(&[ex(1, HERE, "ses_a").turn], false, 2)).unwrap())
        .unwrap();
    let Ok(o) = open_any(&lens(&s, HERE), &Handle("fld_abc".into()), None) else {
        panic!("it did not open")
    };
    assert!(o.outside, "{}", o.text);
    assert!(
        o.text.contains("of another person's words (outside text"),
        "{}",
        o.text
    );
    let (_d2, s2) = store();
    put(&s2, &ex(1, HERE, "ses_a"));
    s2.append(&records(&node(&[ex(1, HERE, "ses_a").turn], false, 2)).unwrap())
        .unwrap();
    let Ok(o) = open_any(&lens(&s2, HERE), &Handle("fld_abc".into()), None) else {
        panic!("it did not open")
    };
    assert!(!o.outside, "{}", o.text);
}
