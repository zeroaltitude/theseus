//! Opening a fold node by its `fld_…` handle (the data-gap plan's G6): its title and account, said to be a model's
//! summary, its range, and the handles of the exchanges it stands for; an unknown handle, and a node over an
//! exchange the asker's lens does not open, read as no fold here.

use serde_json::json;

use super::super::{fold, open_any};
use super::{ex, lens, put, store, HERE};
use crate::ladder::fold::{records, FoldNode};
use crate::view::Handle;

fn node(turns: &[String], outside: bool) -> FoldNode {
    serde_json::from_value(json!({
        "id": "fld_abc", "place": HERE, "level": 1, "exchanges": turns,
        "first_ms": 1_001_000, "last_ms": 1_002_000, "his": [], "counted": 0, "children": [],
        "title": "The reef survey", "account": "They planned the survey and chose a boat.",
        "marks": {"place": HERE, "audience": "private", "author": "theseus", "outside": outside,
                  "sealed": false, "veiled": false},
        "model": "m-small", "writer": 1, "at_ms": 5,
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
    s.append(&records(&node(&turns, true)).unwrap()).unwrap();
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
    s.append(&records(&node(&[ex(1, HERE, "ses_a").turn], false)).unwrap())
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
