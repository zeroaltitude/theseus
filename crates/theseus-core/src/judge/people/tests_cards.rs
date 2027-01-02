//! The owner's cards about the waiting people (issue 68, `proposal_cards`), played through a whole core: their order,
//! ten at a time, what they quote and never quote, and the people a card of several still stands for.

use serde_json::{json, Value};
use theseus_judge::fake::FakeJev;

use super::tests::until_rows;
use super::tests_groups::{plant, Plant};
use super::tests_sweep::shut_gate;
use crate::ledger::LedgerRow;
use crate::node::Node;
use crate::proposal_cards::{each, more, post, still};
use crate::tests_exchange_end::{session, Rig};

/// A rig where Jev has judged one person, whose row the others are planted from; "Orrin Vale" is held.
async fn start() -> (FakeJev, Rig, LedgerRow) {
    let (jev, r, _private, _shared) = shut_gate(2.0).await;
    let one =
        json!([{"name": "Wren Halloway", "handles": [], "role_line": "", "evidence": ["L1"]}]);
    (r.fake.script.lock().unwrap()).push_back(super::tests::answer(one));
    r.core.people_sweep("nightly").await.unwrap();
    let template = until_rows(&r.core.store, "judge.call", 1).await.remove(0);
    let orrin = theseus_protocol::OntologyCategoryAddParams {
        kind: Some("person".into()),
        name: "Orrin Vale".into(),
        ..Default::default()
    };
    r.core.ontology_category_add(&orrin, "the CLI").unwrap();
    (jev, r, template)
}

/// `name` proposed for a conversation of its own in which `said` was said, and whether Jev kept those words.
fn said_of(r: &Rig, t: &LedgerRow, name: &str, said: &str, kept: bool) -> String {
    let sid = session(&r.core, None);
    let n = Node::user(&sid, None, "owner", said);
    r.core.store.append(&[n.record().unwrap()]).unwrap();
    let mut t = t.clone();
    t.data["context"]["candidate"]["evidence"] = match kept {
        true => json!([format!("owner: {said}")]),
        false => json!([]),
    };
    t.data["context"]["evidence_nodes"] = if kept { json!([n.id]) } else { json!([]) };
    let whom = if name == "Orrin Vale" {
        "orrin-vale"
    } else {
        "new_person"
    };
    let p = Plant {
        sid: sid.clone(),
        name: name.into(),
        confidence: 0.8,
        whom,
    };
    plant(r, &t, &[p]);
    sid
}

/// The cards posted after the first `n`.
fn cards(r: &Rig, n: usize) -> Vec<Value> {
    (r.core
        .outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter())
    .filter(|a| crate::outbox::kind_of(a) == "proposal_card")
    .skip(n)
    .map(|a| crate::outbox::body_of(a).clone())
    .collect()
}

fn text(v: &Value) -> &str {
    v["text"].as_str().unwrap()
}

#[tokio::test]
async fn ten_at_a_time_the_often_named_first_and_the_rest_ten_to_a_card() {
    let (_jev, r, t) = start().await;
    for i in 0..9 {
        for k in 0..2 {
            said_of(
                &r,
                &t,
                &format!("Skerry{i} Holm{i}"),
                &format!("Skerry{i} came, {k}."),
                true,
            );
        }
    }
    for i in 0..13 {
        said_of(
            &r,
            &t,
            &format!("Tern{i} Mallow{i}"),
            &format!("Tern{i} wrote once."),
            true,
        );
    }
    let since = theseus_protocol::now_unix_ms();
    let p = post(&r.core, since, 10, 0.0).unwrap();
    // Wren Halloway, the rig's own, came up once as well: 14 such names.
    assert_eq!((p.cards, p.people, p.left), (10, 9 + 10, 4), "{p:?}");
    let first = cards(&r, 0);
    assert_eq!(first.len(), 11, "ten, and the button for more");
    assert!(
        (first[..9].iter()).all(|c| text(c).contains("👤 **Skerry") && text(c).contains("2 conv"))
    );
    assert_eq!(first[0]["row"][0][1], "Accept");
    let many = &first[9];
    assert!(text(many).contains("10 names that came up once"));
    assert_eq!(
        text(many).matches("\n- **").count(),
        10,
        "every name listed"
    );
    assert!(
        text(&first[10]).contains("4 people beyond these wait"),
        "{}",
        first[10]
    );

    // The next are the four left, once however often the button is pressed.
    let was = first[10]["row"][0][0].as_str().unwrap();
    let was = was.strip_prefix("prop:M:").unwrap();
    let p = more(&r.core, was).unwrap().unwrap();
    assert_eq!((p.cards, p.people, p.left), (1, 4, 0), "{p:?}");
    assert!(more(&r.core, was).unwrap().is_none());
    assert_eq!(cards(&r, 11).len(), 1, "and no button after the last");

    // The card of ten stands for those who still wait as it showed them.
    let id = many["row"][0][0].as_str().unwrap();
    let id = id.strip_prefix("prop:R:").unwrap();
    let now = still(&r.core, id).unwrap().0;
    assert_eq!(now.len(), 10);
    let no = theseus_protocol::OntologyProposalRejectAllParams {
        judgments: now[0].judgments.clone(),
        ..Default::default()
    };
    r.core.ontology_proposal_reject_all(&no, "the CLI").unwrap();
    said_of(&r, &t, &now[1].name, "Once more.", true);
    assert_eq!(still(&r.core, id).unwrap().0.len(), 8);
    assert_eq!(each(&r.core, id).unwrap(), Some(8));
    assert_eq!(each(&r.core, id).unwrap(), None, "pressed twice");
    assert_eq!(cards(&r, 12).len(), 8);
    assert!(cards(&r, 12).iter().all(|c| text(c).contains("👤")));
    assert!(still(&r.core, "none").unwrap().0.is_empty());
}

#[tokio::test]
async fn people_he_has_are_one_card_to_accept() {
    let (_jev, r, t) = start().await;
    for k in 0..3 {
        said_of(
            &r,
            &t,
            "Orrin Vale",
            &format!("Orrin Vale came, {k}."),
            true,
        );
    }
    let held = |name: &str| theseus_protocol::OntologyCategoryAddParams {
        kind: Some("person".into()),
        name: name.into(),
        ..Default::default()
    };
    for name in ["Pell Garrow", "Isla Quill"] {
        r.core
            .ontology_category_add(&held(name), "the CLI")
            .unwrap();
        said_of(&r, &t, name, &format!("{name} came."), true);
    }
    post(&r.core, theseus_protocol::now_unix_ms(), 10, 0.0).unwrap();
    let got = cards(&r, 0);
    assert_eq!(got[0]["row"][0][1], "Accept all");
    assert!(
        text(&got[0]).contains("3 people you have already"),
        "{}",
        got[0]
    );
    assert!(
        text(&got[0]).contains("**Orrin Vale**, 3 conversations: "),
        "{}",
        got[0]
    );

    // Accepted together, each goes to the person he has: nobody is made.
    let id = got[0]["row"][0][0].as_str().unwrap();
    let people = still(&r.core, id.strip_prefix("prop:A:").unwrap())
        .unwrap()
        .0;
    let yes = theseus_protocol::OntologyProposalAcceptAllParams {
        judgments: people.iter().flat_map(|g| g.judgments.clone()).collect(),
        ..Default::default()
    };
    let o = || r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let before = o().categories().count();
    let done = r
        .core
        .ontology_proposal_accept_all(&yes, "the CLI")
        .unwrap();
    assert_eq!((done.accepted.len(), done.left.len()), (5, 0), "{done:?}");
    assert_eq!(o().categories().count(), before);
}

#[tokio::test]
async fn a_card_quotes_the_kept_lines_else_the_conversation_and_never_what_is_held_back() {
    let (_jev, r, t) = start().await;
    // Each name comes up twice, so each has a card of its own.
    let two = |name: &str, a: &str, b: &str, kept: bool| {
        (
            said_of(&r, &t, name, a, kept),
            said_of(&r, &t, name, b, kept),
        )
    };
    two(
        "Pell Garrow",
        "Rain. Pell Garrow mended the boat. Pell Marsh slept.",
        "Nothing here.",
        true,
    );
    two(
        "Isla Quill",
        "They asked Isla about tides.",
        "Nothing here.",
        false,
    );
    two("Marlo Reed", "He left no name.", "Nor did she.", true);
    two(
        "Tern Ashby",
        "Tern Ashby has the key jev-test-key-0123456789 now.",
        "No.",
        true,
    );
    two(
        "Will Stone",
        "I will send it. Will you?",
        "Stone Marsh slept.",
        true,
    );
    two(
        "Kes Holm",
        "Kes Holm met Odo Finch.",
        "Kes Holm slept.",
        true,
    );
    two("Tern Mallow", "Tern Mallow ate.", "No.", true);
    two("Tern", "Tern ran.", "Tern sat.", true);
    let (gone, _) = two("Una Skerry", "Una Skerry sang.", "No.", true);
    let never = said_of(&r, &t, "Odo Finch", "Odo Finch left.", true);
    let odo = (r.core.people_waiting(0.0).unwrap().0.into_iter())
        .find(|g| g.name == "Odo Finch")
        .unwrap();
    let no = theseus_protocol::OntologyProposalNeverParams {
        judgments: odo.judgments,
        ..Default::default()
    };
    r.core.ontology_proposal_never(&no, "the CLI").unwrap();
    // Una's message is erased: its newest record is the tombstone.
    let (_, n) = r.core.store.session_nodes(&gone).unwrap().remove(0);
    let n = n.erased(1, "the CLI");
    r.core.store.append(&[n.record().unwrap()]).unwrap();

    post(&r.core, theseus_protocol::now_unix_ms(), 10, 0.0).unwrap();
    let all = cards(&r, 0);
    let of = |name: &str| {
        let c = all
            .iter()
            .find(|c| text(c).contains(&format!("**{name}**")));
        text(c.unwrap_or_else(|| panic!("no card of {name}"))).to_string()
    };
    let pell = of("Pell Garrow");
    assert!(
        pell.contains("> “Pell Garrow mended the boat.” (the terminal or the web page, "),
        "{pell}"
    );
    assert!(
        !pell.contains("Rain") && !pell.contains("Marsh") && !pell.contains("ses_"),
        "{pell}"
    );
    assert!(
        of("Isla Quill").contains("“They asked Isla about tides.”"),
        "read from the conversation"
    );
    for none in ["Marlo Reed", "Una Skerry", "Will Stone"] {
        assert!(
            of(none).contains("No sentence that names them could be found"),
            "{}",
            of(none)
        );
    }
    let tern = of("Tern Ashby");
    assert!(
        tern.contains("“Tern Ashby has the key") && !tern.contains("0123456789"),
        "{tern}"
    );
    // A bare first name that two people hold is never accepted in bulk: its card has Reject alone.
    let bare = all.iter().find(|c| text(c).contains("**Tern**")).unwrap();
    let words: Vec<&Value> = (bare["row"].as_array().unwrap().iter())
        .map(|b| &b[1])
        .collect();
    assert_eq!(words, ["Reject"], "{bare}");
    let kes = of("Kes Holm");
    assert!(kes.contains("“Kes Holm slept.”"), "{kes}");
    assert!(
        all.iter().all(|c| !text(c).contains("Odo")),
        "the owner said never"
    );
    assert!(all.iter().all(|c| !text(c).contains(&never)));
}

/// A message quoted on a card and erased since: the card is not to be answered with its words on it.
#[tokio::test]
async fn a_card_knows_when_a_message_it_quotes_was_erased() {
    let (_jev, r, t) = start().await;
    let said = said_of(&r, &t, "Pell Garrow", "Pell Garrow mended the boat.", true);
    said_of(&r, &t, "Pell Garrow", "No.", true);
    for _ in 0..2 {
        said_of(&r, &t, "Marlo Reed", "He left no name.", true);
    }
    post(&r.core, theseus_protocol::now_unix_ms(), 10, 0.0).unwrap();
    let all = cards(&r, 0);
    let gone = |name: &str| {
        let card = all.iter().find(|c| text(c).contains(name)).unwrap();
        let id = card["row"][0][0].as_str().unwrap().rsplit(':').next();
        crate::proposal_cards::quote_gone(&r.core, id.unwrap()).unwrap()
    };
    assert!(!gone("Pell Garrow") && !gone("Marlo Reed"), "none erased");
    let (_, n) = r.core.store.session_nodes(&said).unwrap().remove(0);
    let n = n.erased(1, "the CLI");
    r.core.store.append(&[n.record().unwrap()]).unwrap();
    assert!(gone("Pell Garrow") && !gone("Marlo Reed"));
}
