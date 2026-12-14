//! What `look.theseus` is asked for (issue 26). What it says is played through
//! the whole core in `config_change/tests_look.rs`.

use serde_json::json;

use super::*;

/// No part named is every part, in the order they are given; a part named once
/// is given once; an unknown one is refused and names the choices.
#[test]
fn the_parts_are_all_by_default_and_checked_when_named() {
    assert_eq!(parts_of(&json!({})).unwrap(), PARTS.to_vec());
    assert_eq!(parts_of(&json!({"what": []})).unwrap(), PARTS.to_vec());
    assert_eq!(
        parts_of(&json!({"what": ["build", "profiles", "build"]})).unwrap(),
        ["profiles", "build"]
    );
    let e = parts_of(&json!({"what": ["keys"]})).unwrap_err();
    assert!(e.contains("profiles, providers, health, build"), "{e}");
    assert!(
        parts_of(&json!({"key": "x"})).is_err(),
        "no other key is taken"
    );
}

/// The ontology is a part that may be named and is not part of "everything".
#[test]
fn the_ontology_is_askable_and_not_in_the_default() {
    assert!(!PARTS.contains(&"ontology"));
    assert_eq!(
        parts_of(&json!({"what": ["ontology", "build"]})).unwrap(),
        ["build", "ontology"]
    );
    assert_eq!(
        parts_of(&json!({"what": ["ontology"]})).unwrap(),
        ["ontology"]
    );
    assert_eq!(parts_of(&json!({})).unwrap(), PARTS.to_vec());
}

/// `proposals` is askable, and not in the default: it names people.
#[test]
fn the_proposals_are_askable_and_not_in_the_default() {
    assert!(!PARTS.contains(&"proposals"));
    assert_eq!(
        parts_of(&json!({"what": ["proposals", "build"]})).unwrap(),
        ["build", "proposals"]
    );
    assert_eq!(parts_of(&json!({})).unwrap(), PARTS.to_vec());
}

/// A page and a floor mean something for `proposals` alone, and are checked: a call that gives them
/// without naming it is refused, and a page past the ceiling or a floor that is not a probability too.
#[test]
fn the_page_and_the_floor_are_checked() {
    let ask = ask_of(&json!({"what": ["proposals"]})).unwrap();
    assert_eq!((ask.limit, ask.min_confidence), (PROPOSALS_PAGE, None));
    let ask = ask_of(&json!({"what": ["proposals"], "limit": 100, "min_confidence": 0.8})).unwrap();
    assert_eq!((ask.limit, ask.min_confidence), (100, Some(0.8)));
    for bad in [
        json!({"what": ["proposals"], "limit": 0}),
        json!({"what": ["proposals"], "limit": 101}),
        json!({"what": ["proposals"], "min_confidence": 1.5}),
        json!({"what": ["proposals"], "min_confidence": -0.1}),
        json!({"what": ["ontology"], "limit": 5}),
        json!({"limit": 5}),
        json!({"min_confidence": 0.5}),
    ] {
        assert!(ask_of(&bad).is_err(), "{bad}");
    }
    // Without them, the other parts are asked as before.
    assert!(ask_of(&json!({"what": ["ontology"]})).is_ok());
    assert!(ask_of(&json!({})).is_ok());
}

/// A listing says each person once with their sessions, how sure Jev is, and the key an answer names;
/// the first names inside a row and an ambiguous one are said; every count of what was left out is
/// said; and no handle, no session title and no role line reaches the words.
#[test]
fn a_listing_is_words_with_the_counts_and_never_a_handle_or_a_title() {
    use theseus_protocol::{OntologyPersonProposals, OntologyProposal, OntologyProposalsResult};
    let ask = Ask {
        limit: 25,
        min_confidence: Some(0.6),
        matching: None,
    };
    let r = OntologyProposalsResult {
        people: vec![
            OntologyPersonProposals {
                key: "name:ada quill".into(),
                name: "Ada Quill".into(),
                new: true,
                as_person: "Ada Quill".into(),
                judgments: vec!["jdg_1".into()],
                sessions: 3,
                confidence_min: 0.61,
                confidence_max: 0.85,
                bands: vec!["confirm".into(), "escalate".into()],
                handles: vec!["email:ada.quill@example.test".into()],
                role_line: Some("INVENTED-ROLE-LINE keeps the lighthouse".into()),
                titles: vec!["INVENTED-TITLE about the tide table".into()],
                first_names: vec!["Ada".into()],
                real_min: Some(0.88),
                real_max: Some(0.97),
                ..Default::default()
            },
            OntologyPersonProposals {
                key: "name:tern".into(),
                name: "Tern".into(),
                new: true,
                sessions: 1,
                confidence_min: 0.72,
                confidence_max: 0.72,
                bands: vec!["confirm".into()],
                ambiguous: vec!["Tern Ashby".into(), "Tern Mallow".into()],
                ..Default::default()
            },
        ],
        people_more: 7,
        proposals: vec![OntologyProposal {
            judgment: "jdg_9".into(),
            session_id: "ses_secret".into(),
            session_title: Some("INVENTED-TITLE about the tide table".into()),
            topic: Some("topic:harbor".into()),
            topic_name: Some("Harbor".into()),
            new_topic: false,
            confidence: 0.9,
            band: "act".into(),
            at_ms: 0,
            person: None,
        }],
        more: 2,
        hidden: 4,
    };
    let said = proposals_words(&r, &ask);
    for part in [
        " at 0.60 or more",
        "People: 2 shown, 7 more. Topics: 1 shown, 2 more. 4 hidden",
        "- Ada Quill · person, new · 3 sessions · 0.61–0.85 · confirm/escalate · real 0.88–0.97 · first names inside: Ada · key name:ada quill",
        "- Tern · person, new · 1 session · 0.72 · confirm · AMBIGUOUS, a first name of: Tern Ashby, Tern Mallow (never taken in bulk) · key name:tern",
        "- topic: Harbor · 0.90 · act",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    for never in [
        "example.test",
        "INVENTED-ROLE-LINE",
        "INVENTED-TITLE",
        "ses_secret",
    ] {
        assert!(!said.contains(never), "{never} in {said}");
    }
}

/// With none waiting it says so, and says what the floor was and how many names are never listed.
#[test]
fn an_empty_listing_says_so() {
    use theseus_protocol::OntologyProposalsResult;
    let plain = Ask {
        limit: 25,
        min_confidence: None,
        matching: None,
    };
    assert_eq!(
        proposals_words(&OntologyProposalsResult::default(), &plain),
        "Proposals: none wait.\n"
    );
    let floored = Ask {
        limit: 25,
        min_confidence: Some(0.9),
        matching: None,
    };
    let r = OntologyProposalsResult {
        hidden: 3,
        ..Default::default()
    };
    let said = proposals_words(&r, &floored);
    assert!(said.contains("none wait at 0.90 or more"), "{said}");
    assert!(said.contains("3 more are the owner's"), "{said}");
}

/// `match` filters the ontology part as well as the log; a call that names both parts and gives it, an empty
/// one, and one that names neither are refused.
#[test]
fn match_filters_the_ontology_part_too_and_never_both_at_once() {
    let ask = ask_of(&json!({"what": ["ontology"], "match": " Reef "})).unwrap();
    assert_eq!(ask.matching.as_deref(), Some("reef"));
    assert_eq!(
        ask_of(&json!({"what": ["ontology"]})).unwrap().matching,
        None
    );
    for bad in [
        json!({"match": "x"}),
        json!({"what": ["ontology", "log"], "match": "x"}),
        json!({"what": ["ontology"], "match": "  "}),
        json!({"what": ["ontology"], "since": "1h"}),
    ] {
        assert!(ask_of(&bad).is_err(), "{bad}");
    }
}

/// The ontology part shows each category's and person's id, which `context.history` takes as a label, and a
/// `match` keeps only the ones whose name or id holds it, past the lists' bounds.
#[tokio::test]
async fn the_ontology_part_shows_ids_and_a_match_finds_one_past_the_bounds() {
    use theseus_ontology::{Category, CategoryId, Origin, Record};
    let r = crate::tests_places::rig();
    let mut records: Vec<Record> = (0..CATEGORIES_MAX + 5)
        .map(|i| {
            let id = CategoryId::new("topic", &format!("t{i:03}")).unwrap();
            Record::Category(Category::new(id, format!("Topic {i:03}"), "operator"))
        })
        .collect();
    let reefs = CategoryId::new("topic", "zebra-reefs").unwrap();
    records.push(Record::Category(Category::new(
        reefs,
        "Zebra reefs",
        "operator",
    )));
    let ada = CategoryId::new("person", "ada").unwrap();
    records.push(Record::Category(Category::new(ada, "Ada", "operator")));
    r.core
        .runner
        .ontology
        .write(&r.core.store, records, Origin::Operator, |_| Ok(vec![]))
        .unwrap();
    let all = ontology(&r.core, None);
    assert!(all.contains("topic Topic 000 (topic:t000)"), "{all}");
    assert!(all.contains("- Ada (person:ada)"), "{all}");
    assert!(!all.contains("zebra-reefs"), "past the bound: {all}");
    let found = ontology(&r.core, Some("reef"));
    assert!(
        found.contains("topic Zebra reefs (topic:zebra-reefs)"),
        "{found}"
    );
    assert!(!found.contains("Topic 000"), "{found}");
    assert!(!found.contains("Ada"), "{found}");
}
