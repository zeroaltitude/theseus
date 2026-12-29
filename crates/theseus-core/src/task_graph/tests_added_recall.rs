//! His own message added to a run of his, with memory live: a recall of his own words is nothing from outside, and one that
//! holds anything else keeps the card. And a fold in the view, whose every exchange is read for what came late.

use super::*;
use crate::config::MemoryMode;

/// What the recall of a turn may find, in another conversation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Note {
    /// His own message, with his mark.
    His,
    /// A reply of Theseus's.
    Reply,
    /// A message no mark proves to be his.
    Unmarked,
    /// A page.
    Page,
    /// His own message, and a page with it.
    Both,
}

const OLD: &str = "the bollards on the north quay were painted in spring";

/// Memory finds `note` for every message from now on.
pub(super) fn remembers(a: &Asked, note: Note) {
    use crate::node::{Body, Node};
    let store = &a.core.store;
    let elsewhere =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    let sid = elsewhere.session_id.clone();
    store.put_session(&sid, &elsewhere).unwrap();
    let said = |marked: bool| {
        let n = Node::user(&sid, None, "sock#1", OLD);
        let mut records = vec![n.record().unwrap()];
        if marked {
            let mark = OwnerMark {
                node: n.id,
                in_person: true,
                owner_handle: None,
                peer: Peer::Person,
                agent: None,
                surface: "cli".into(),
                place: "local".into(),
                arrived_session: sid.clone(),
                ran_session: sid.clone(),
                author: None,
                at_ms: 1,
            };
            records.push(crate::exchange::mark_record(&mark).unwrap());
        }
        store.append(&records).unwrap();
    };
    match note {
        Note::His => said(true),
        Note::Unmarked => said(false),
        Note::Page => drop(read_a_page(store, &sid)),
        Note::Both => {
            said(true);
            read_a_page(store, &sid);
        }
        Note::Reply => {
            let mut n = Node::user(&sid, None, "x", "");
            n.origin = crate::node::Origin::Agent;
            n.body = serde_json::from_value::<Body>(json!({
                "kind": "assistant_message", "model": "m", "provider": "fake",
                "blocks": [{"type": "text", "text": OLD}],
            }))
            .unwrap();
            store.append(&[n.record().unwrap()]).unwrap();
        }
    }
    let ask = crate::tests_recall::index_of(&a.core, vec![sid]);
    a.core.runner.memory.set_ask(ask);
}

/// How many notes the turn `turn` recalled.
pub(super) fn recalled(a: &Asked, turn: &str) -> usize {
    let nodes = a.core.store.session_nodes(&a.session).unwrap();
    (nodes.iter())
        .filter(|(_, n)| n.turn_id.as_deref() == Some(turn))
        .map(|(_, n)| match &n.body {
            crate::node::Body::Recall { items, .. } => items.len(),
            _ => 0,
        })
        .sum()
}

/// With memory live nearly every turn recalls something, and writes it after his message. A recall of his own words, or of
/// Theseus's, is nothing from outside: his message is added at once and he is told. One that holds anything else, beside
/// his own words too, keeps the card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recall_of_his_own_words_does_not_ask() {
    for note in [Note::His, Note::Reply] {
        let a = Asked::with_memory(MemoryMode::Live).await;
        remembers(&a, note);
        let before = a.task();
        let res = a
            .says(owner(), ADDS, (&a.run, "adds"), vec![a.call("widens")])
            .await;
        assert_eq!(recalled(&a, &res.turn_id), 1, "{note:?}: it was recalled");
        assert_eq!(res.awaiting_confirm, None, "{note:?}: no card");
        assert!(proposed(&a.core).is_empty(), "{note:?}");
        assert_eq!(a.task().objective, format!("{}; {ADDS}", before.objective));
        assert_eq!(a.told().len(), 1, "{note:?}: he is told, once");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recall_with_a_source_from_outside_still_asks() {
    for (note, found) in [(Note::Unmarked, 1), (Note::Page, 1), (Note::Both, 2)] {
        let a = Asked::with_memory(MemoryMode::Live).await;
        remembers(&a, note);
        let before = a.task();
        let res = a
            .says(owner(), ADDS, (&a.run, "adds"), vec![a.call("widens")])
            .await;
        assert_eq!(recalled(&a, &res.turn_id), found, "{note:?}: recalled");
        assert!(res.awaiting_confirm.is_some(), "{note:?}: it asks");
        assert_eq!(proposed(&a.core)[0]["card"], "outside", "{note:?}");
        assert_eq!(a.task().objective, before.objective, "{note:?}");
        assert!(a.told().is_empty(), "{note:?}");
    }
}

/// Which task his words are for is held as strictly as before: a recall in the current exchange, of his own words too, is
/// still read as what may have swayed it, so a run a model worded asks. (A recalled reply may repeat a page that another
/// conversation read, which nothing here shows.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_any_recall_a_run_the_model_worded_still_asks() {
    use theseus_protocol::work::card::{Started, StartedBy};
    for note in [Note::His, Note::Reply] {
        let a = Asked::with_memory(MemoryMode::Live).await;
        let key = format!("session.started.{}", a.task().session.unwrap());
        let started = Started::new(StartedBy::Conversation, None);
        let row = NewRecord::json(kinds::META, Some(&key), &started).unwrap();
        a.core.store.append(&[row]).unwrap();
        remembers(&a, note);
        let before = a.task();
        let res = a
            .says(owner(), ADDS, (&a.run, "adds"), vec![a.call("widens")])
            .await;
        assert_eq!(recalled(&a, &res.turn_id), 1, "{note:?}: it was recalled");
        assert!(res.awaiting_confirm.is_some(), "{note:?}: it asks");
        assert!(words_asked(&a).is_empty(), "{note:?}: Jev is not asked");
        assert_eq!(a.task().objective, before.objective, "{note:?}");
    }
}

/// What befell the exchanges of a fold.
#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Clean,
    /// A page came to this one after his message.
    Late(usize),
    /// This one has no end on record.
    Open(usize),
    /// The middle one is not in the store.
    Gone,
}

/// A fold shows all its exchanges: a page that came late to any of them in another conversation, after his message, counts,
/// and not to the newest alone. So does a fold with one that had not ended, or that cannot be read.
#[tokio::test]
async fn a_late_page_in_any_exchange_of_a_fold_counts() {
    // Two of its exchanges are of one conversation, the newest is of another.
    const TURNS: [(&str, &str); 3] = [
        ("trn_quay_1", "ses_quay"),
        ("trn_quay_2", "ses_quay"),
        ("trn_pier_1", "ses_pier"),
    ];
    let mut wrong = Vec::new();
    for (what, counts) in [
        (What::Clean, false),
        (What::Late(2), true),
        (What::Late(1), true),
        (What::Late(0), true),
        (What::Open(0), true),
        (What::Gone, true),
    ] {
        let (_dir, core, _model) = judging_core();
        let store = &core.store;
        for (i, (turn, session)) in TURNS.into_iter().enumerate() {
            read_a_page_in(store, session, Some(turn));
            let ended = theseus_protocol::now_unix_ms();
            let ex = Exchange {
                turn_id: turn.into(),
                session_id: session.into(),
                place: "local".into(),
                private: true,
                opened_by: Opener::Message,
                person: Some(OWNER.into()),
                start_ms: ended,
                end_ms: (what != What::Open(i)).then_some(ended),
                ask: None,
                reply: None,
                messages: vec![],
                stop: None,
                rebuilt: false,
            };
            if (what, i) != (What::Gone, 1) {
                let row = crate::exchange::exchange_record(&ex).unwrap();
                store.append(&[row]).unwrap();
            }
        }
        let ids = TURNS.map(|(turn, _)| turn);
        crate::tests_view_record::fold_node(&core, "fold_harbour", "local", 1, &ids, 1);
        let mut fold =
            crate::tests_view_record::fold_piece("local", 1, (ids[0], ids[2]), "fold_harbour");
        fold.marks.outside = true;

        let now = submit(&core, owner(), "make it the north side only", None).await;
        let ex = crate::exchange::exchange(store, &now.turn_id).unwrap();
        let counted = || outside_since(store, &now.session_id, &now.turn_id, ex.as_ref());
        assert!(!counted(), "the turn itself is clean");
        let at = theseus_protocol::now_unix_ms();
        comes("the next millisecond", || {
            theseus_protocol::now_unix_ms() > at
        })
        .await;
        if let What::Late(i) = what {
            read_a_page_in(store, TURNS[i].1, Some(TURNS[i].0));
        }
        let mut view = crate::view::record::tests::view(1);
        view.shown.truncate(1);
        view.shown[0].piece = fold;
        crate::view::record::keep(store, &now.turn_id, "cmp_fold", &view).unwrap();
        if counted() != counts {
            wrong.push(what);
        }
    }
    assert!(wrong.is_empty(), "read wrongly: {wrong:?}");
}

/// A fork's transcript begins with what it inherited, as it was at the fork: a page that came to that exchange later, in the
/// conversation it is from, stands only there. One stamped in the very millisecond of his message counts too.
#[tokio::test]
async fn a_page_late_to_an_exchange_a_fork_inherited_counts() {
    let (_dir, core, _model) = judging_core();
    let store = &core.store;
    let first = submit(&core, owner(), "hello", None).await;
    let inherited = store.session_nodes(&first.session_id).unwrap();
    let mut nodes: Vec<_> = inherited.into_iter().map(|(_, n)| n).collect();
    nodes.push(crate::node::Node::user(
        "ses_fork",
        Some("trn_fork"),
        "sock#1",
        "go on",
    ));
    let ids = [first.turn_id.as_str()];
    crate::tests_view_record::fold_node(&core, "fold_one", "local", 1, &ids, 1);
    let fold = crate::tests_view_record::fold_piece("local", 1, (ids[0], ids[0]), "fold_one");
    let at = theseus_protocol::now_unix_ms();
    assert!(ended_before(store, &nodes, &fold, at), "it had ended");
    let page = read_a_page_in(store, &first.session_id, Some(&first.turn_id));
    let page = store.get_node(&page).unwrap().unwrap().1;
    for ms in [at.min(page.created_at_ms), page.created_at_ms] {
        assert!(!ended_before(store, &nodes, &fold, ms), "a page came late");
    }
}
