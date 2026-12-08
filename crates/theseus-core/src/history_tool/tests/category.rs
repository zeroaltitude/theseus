//! A category as the label (issue 85; the data-gap plan's lane 1), both ways: a topic held only by sessions
//! that have no exchange (as imported ones), paged newest first; a person's exchanges and sessions in one order;
//! an unknown id answered with the nearest names; a merged one followed; a retired one and a never'd person
//! told; a page's cost whatever the category holds; a self-loop scope that a label does not widen; and the one
//! place check, which refuses nowhere today.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_ontology::{Category, CategoryId, MemberList, Membership, Origin, Record};
use theseus_store::{kinds, NewRecord};

use super::super::category::{self, refused_in, Asked};
use super::super::page::SelfScope;
use super::{answer, args, ex, lens, noon_nov, pov, put, Board, Ex, HERE};
use crate::exchange::{touch, Root};
use crate::places::PlaceClass;
use crate::view::timeline::Cursor;
use crate::view::Present;
use crate::Core;

fn id(kind: &str, local: &str) -> CategoryId {
    CategoryId::new(kind, local).unwrap()
}

/// `answer` for session `me`'s turn, from `HERE`.
async fn call(core: &Arc<Core>, me: &str, v: Value) -> Result<String, String> {
    answer(
        core,
        &Board::default(),
        (me, "t"),
        &pov(HERE, Present::Open),
        &args(v),
    )
    .await
    .map(|o| o.text)
}

fn write(core: &Core, records: Vec<Record>) {
    core.runner
        .ontology
        .write(&core.store, records, Origin::Operator, |_| Ok(vec![]))
        .unwrap();
}

fn filed(session: &str, kind: &str, c: &CategoryId, at: u64) -> Record {
    Record::Members(MemberList {
        session: session.into(),
        kind: kind.into(),
        members: vec![Membership::operator(c.clone(), at)],
    })
}

/// A topic held only by sessions no exchange is in (as the imported ones): every session is reachable, newest
/// filed first, a page at a time, each with its newest words where it has them.
#[tokio::test]
async fn a_topic_held_only_by_sessions_with_no_exchange_lists_them_newest_first_a_page_at_a_time() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    let reefs = id("topic", "reefs");
    write(
        &r.core,
        vec![Record::Category(Category::new(
            reefs.clone(),
            "Reefs",
            "operator",
        ))],
    );
    let sessions: Vec<String> = (0..14).map(|i| format!("ses_imp{i:02}")).collect();
    write(
        &r.core,
        (sessions.iter().enumerate())
            .map(|(i, s)| filed(s, "topic", &reefs, noon_nov(11) + i as u64))
            .collect(),
    );
    // One of them has words on record.
    put(
        &r.core.store,
        &Ex {
            words: "the reef survey".into(),
            ..ex(1, "import:notes", "ses_imp13")
        },
    );
    let first = call(&r.core, &me, json!({"label": "topic:reefs"}))
        .await
        .unwrap();
    assert!(first.contains("topic:reefs (Reefs)"), "{first}");
    assert!(first.contains("14 sessions hold it"), "{first}");
    let at = |t: &str, s: &str| t.find(s).unwrap_or_else(|| panic!("{s} in {t}"));
    assert!(
        at(&first, "ses_imp13") < at(&first, "ses_imp12"),
        "newest first"
    );
    assert!(first.contains("the reef survey"), "{first}");
    assert!(!first.contains("ses_imp03"), "a page holds ten: {first}");
    assert!(
        first.contains("More: call again with the same label and before"),
        "{first}"
    );
    let next: Value = serde_json::from_str(
        first
            .split("before ")
            .last()
            .unwrap()
            .split(" (look")
            .next()
            .unwrap(),
    )
    .unwrap();
    let second = call(
        &r.core,
        &me,
        json!({"label": "topic:reefs", "before": next}),
    )
    .await
    .unwrap();
    for s in &sessions[..4] {
        assert!(second.contains(s.as_str()), "{s}: {second}");
    }
    assert!(!second.contains("ses_imp04"), "no session twice: {second}");
    assert!(
        second.contains("That is everything filed under it."),
        "{second}"
    );
    // The name reads as the id does.
    let by_name = call(&r.core, &me, json!({"label": "reefs"})).await.unwrap();
    assert!(by_name.contains("topic:reefs (Reefs)"), "{by_name}");
}

/// A person: the exchanges their handle opened and the sessions filed under them, in one order, newest first;
/// another person's exchange is not theirs.
#[tokio::test]
async fn a_person_reads_the_exchanges_their_handle_opened_and_the_sessions_filed_under_them() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    let ada = id("person", "ada");
    let mut c = Category::new(ada.clone(), "Ada", "operator");
    c.handles = vec!["discord:555".into()];
    write(&r.core, vec![Record::Category(c)]);
    let theirs = crate::tests_places::session(&r.core, None);
    for (i, who, at) in [
        (1, "discord:555", noon_nov(12)),
        (2, "discord:777", noon_nov(13)),
    ] {
        let e = Ex {
            person: Some(who),
            at,
            words: format!("asked by {who}"),
            ..ex(i, "discord:dm:555", &theirs)
        };
        put(&r.core.store, &e);
        r.core
            .store
            .append(
                &touch(Root::Person(who), &e.turn, &theirs, at)
                    .into_iter()
                    .collect::<Vec<_>>(),
            )
            .unwrap();
    }
    write(
        &r.core,
        vec![filed("ses_old", "person", &ada, noon_nov(11))],
    );
    let t = call(&r.core, &me, json!({"label": "person:ada"}))
        .await
        .unwrap();
    assert!(t.contains("asked by discord:555"), "{t}");
    assert!(!t.contains("asked by discord:777"), "{t}");
    assert!(
        t.find("turn_0001").unwrap() < t.find("ses_old").unwrap(),
        "newest first: {t}"
    );
    assert!(
        t.contains("outside text"),
        "another person's words are marked: {t}"
    );
}

/// An unknown id answers "no such category" with the nearest names, never "history is exhausted".
#[tokio::test]
async fn an_unknown_id_answers_no_such_category_with_the_nearest_names() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    write(
        &r.core,
        vec![
            Record::Category(Category::new(id("topic", "reefs"), "Reefs", "operator")),
            Record::Category(Category::new(id("topic", "kelp"), "Kelp", "operator")),
        ],
    );
    let t = call(&r.core, &me, json!({"label": "topic:reef"}))
        .await
        .unwrap();
    assert!(t.starts_with("No such category: topic:reef."), "{t}");
    assert!(t.contains("- topic:reefs (Reefs)"), "{t}");
    assert!(!t.contains("exhausted"), "{t}");
    // A label no category is and no kind holds reads the touch timeline, as before.
    let thing = call(&r.core, &me, json!({"label": "file:src/main.rs"}))
        .await
        .unwrap();
    assert!(!thing.contains("No such category"), "{thing}");
}

/// A merged category reads as the one it was merged into, and says so; a retired one says it is retired; a
/// person on the owner's never list answers "held" and lists nothing.
#[tokio::test]
async fn a_merged_one_is_followed_a_retired_one_is_told_and_a_never_person_is_held() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    let (ada, old, gone, bob) = (
        id("person", "ada"),
        id("person", "ada-l"),
        id("topic", "old-reefs"),
        id("person", "bob"),
    );
    write(
        &r.core,
        vec![
            Record::Category(Category::new(ada.clone(), "Ada", "operator")),
            Record::Category(Category::new(bob.clone(), "Bob", "operator")),
        ],
    );
    write(&r.core, vec![filed("ses_x", "person", &ada, noon_nov(11))]);
    let merged = Category {
        merged_into: Some(ada.clone()),
        ..Category::new(old.clone(), "Ada L", "operator")
    };
    let retired = Category::new(gone.clone(), "Old reefs", "operator").retired(noon_nov(10));
    let never =
        json!({"kind": "person", "name": "Bob", "who": "the owner", "via": "cli", "at_ms": 1});
    r.core
        .store
        .append(&[
            NewRecord::json(
                kinds::META,
                Some(&theseus_ontology::keys::category(&old)),
                &merged,
            )
            .unwrap(),
            NewRecord::json(
                kinds::META,
                Some(&theseus_ontology::keys::category(&gone)),
                &retired,
            )
            .unwrap(),
            NewRecord::json(kinds::META, Some("ontology.never.person.bob"), &never).unwrap(),
        ])
        .unwrap();
    r.core.runner.ontology.forget();
    let t = call(&r.core, &me, json!({"label": "person:ada-l"}))
        .await
        .unwrap();
    assert!(
        t.starts_with("person:ada-l was merged into person:ada"),
        "{t}"
    );
    assert!(t.contains("ses_x"), "{t}");
    let t = call(&r.core, &me, json!({"label": "topic:old-reefs"}))
        .await
        .unwrap();
    assert!(t.starts_with("Category topic:old-reefs was retired"), "{t}");
    let t = call(&r.core, &me, json!({"label": "person:bob"}))
        .await
        .unwrap();
    assert!(t.starts_with("Held: person:bob"), "{t}");
}

/// A category held by 9,468 sessions (the owner's biggest topic) answers one page, within the history deadline,
/// reading only its own keys.
#[tokio::test]
async fn a_category_held_by_thousands_answers_one_page_reading_its_own_keys() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    let big = id("topic", "big");
    write(
        &r.core,
        vec![Record::Category(Category::new(
            big.clone(),
            "Big",
            "operator",
        ))],
    );
    write(
        &r.core,
        (0..9_468u64)
            .map(|i| filed(&format!("ses_{i:05}"), "topic", &big, 1_000 + i))
            .collect(),
    );
    crate::ontology::held::HELD_READ.with(|c| c.set(0));
    let started = std::time::Instant::now();
    let t = call(&r.core, &me, json!({"label": "topic:big"}))
        .await
        .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(t.contains("9468 sessions hold it"), "{t}");
    assert!(t.contains("1. ses_09467"), "{t}");
    assert!(t.contains("10. ses_09458"), "{t}");
    assert!(crate::ontology::held::HELD_READ.with(|c| c.get()) <= 12);
}

/// A self-loop session's scope holds through a label: a session it may not read is not listed.
#[tokio::test]
async fn a_label_does_not_widen_a_self_loop_scope() {
    let r = crate::tests_places::rig();
    let reefs = id("topic", "reefs");
    write(
        &r.core,
        vec![Record::Category(Category::new(
            reefs.clone(),
            "Reefs",
            "operator",
        ))],
    );
    write(
        &r.core,
        vec![filed("ses_other", "topic", &reefs, noon_nov(11))],
    );
    let o = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let mut l = lens(&r.core.store, HERE);
    l.scope = Some(SelfScope {
        session: "ses_self".into(),
        anchor: HERE.into(),
        handed: Default::default(),
    });
    let asked = Asked::Held {
        id: reefs.clone(),
        from: None,
    };
    let got = category::answer(&r.core, &l, &o, asked.clone(), (None, 0, &|c| c)).unwrap();
    assert!(!got.out.text.contains("ses_other"), "{}", got.out.text);
    let open = category::answer(
        &r.core,
        &lens(&r.core.store, HERE),
        &o,
        asked,
        (None, 0, &|c| c),
    )
    .unwrap();
    assert!(open.out.text.contains("ses_other"), "{}", open.out.text);
}

/// What holds today (the owner's D2, 2026-12-08): no place is refused a category's read. A change of that rule is
/// `refused_in`, and this test.
#[test]
fn no_place_is_refused_a_category_today() {
    for class in [PlaceClass::Private, PlaceClass::Shared] {
        assert_eq!(refused_in(class), None, "{class:?}");
    }
}

/// A span's end bounds a page whatever cursor the call gives: a cursor newer than `to` shows nothing after it, for
/// the sessions filed and for a person's exchanges alike (review r1, finding 4).
#[tokio::test]
async fn a_cursor_newer_than_the_span_end_does_not_widen_the_span() {
    let r = crate::tests_places::rig();
    let ada = id("person", "ada");
    let mut c = Category::new(ada.clone(), "Ada", "operator");
    c.handles = vec!["discord:555".into()];
    write(&r.core, vec![Record::Category(c)]);
    for (s, day) in [("ses_d11", 11), ("ses_d13", 13), ("ses_d14", 14)] {
        write(&r.core, vec![filed(s, "person", &ada, noon_nov(day))]);
    }
    let theirs = crate::tests_places::session(&r.core, None);
    let e = Ex {
        person: Some("discord:555"),
        at: noon_nov(13) + 5,
        ..ex(7, "discord:dm:555", &theirs)
    };
    put(&r.core.store, &e);
    r.core
        .store
        .append(
            &touch(Root::Person("discord:555"), &e.turn, &theirs, e.at)
                .into_iter()
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let o = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let mut l = lens(&r.core.store, HERE);
    l.span = Some(crate::recall::when::When {
        said: "to the 12th".into(),
        from_ms: None,
        to_ms: Some(noon_nov(12)),
    });
    let newer = Cursor {
        at_ms: noon_nov(15),
        turn_id: String::new(),
    };
    let asked = Asked::Held {
        id: ada,
        from: None,
    };
    let got = category::answer(&r.core, &l, &o, asked, (Some(&newer), 0, &|c| c)).unwrap();
    let t = got.out.text;
    assert!(t.contains("ses_d11"), "{t}");
    assert!(!t.contains("ses_d13") && !t.contains("ses_d14"), "{t}");
    assert!(!t.contains("turn_0007"), "{t}");
}

/// A page stopped by its reading limit names its position by the turn's token, never by the id of a line its
/// asker may not read (review r1's note).
#[tokio::test]
async fn a_reading_limit_shows_a_token_not_a_skipped_id() {
    let r = crate::tests_places::rig();
    let reefs = id("topic", "reefs");
    write(
        &r.core,
        vec![Record::Category(Category::new(
            reefs.clone(),
            "Reefs",
            "operator",
        ))],
    );
    write(
        &r.core,
        (0..230u64)
            .map(|i| filed(&format!("ses_hid{i:03}"), "topic", &reefs, 1_000 + i))
            .collect(),
    );
    let o = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let mut l = lens(&r.core.store, HERE);
    l.scope = Some(SelfScope {
        session: "ses_self".into(),
        anchor: HERE.into(),
        handed: Default::default(),
    });
    let token = |_: Cursor| Cursor {
        at_ms: 0,
        turn_id: "resume:0".into(),
    };
    let asked = Asked::Held {
        id: reefs,
        from: None,
    };
    let got = category::answer(&r.core, &l, &o, asked, (None, 0, &token)).unwrap();
    let t = got.out.text;
    assert!(t.contains("reading limit"), "{t}");
    assert!(t.contains("resume:0"), "{t}");
    assert!(!t.contains("ses_hid"), "{t}");
    assert_eq!(got.next.unwrap().turn_id, "resume:0");
}
