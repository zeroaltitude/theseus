//! `place.list` over records written as a turn writes them: a place once, its last line his or Theseus's and never
//! another's, a stale place gone, a value of the vault masked, and his private places for his own surfaces alone.

use serde_json::json;
use theseus_store::NewRecord;

use super::super::{exchange_record, mark_record, touch, Opener, OwnerMark, Peer};
use super::*;
use crate::node::{Attachment, Node, Origin};
use crate::places::BoundPlace;
use crate::tests_task_graph::{rig_parts, Rig};

const DM: &str = "discord:dm:42";
const ROOM: &str = "discord:channel:7";
const DAY: u64 = 24 * 60 * 60 * 1000;

/// Who wrote an exchange's message: nobody (a wake's turn), he from a surface, or another person.
enum By {
    Nobody,
    Him(&'static str),
    Other,
}

/// The talk of a shared channel from when it was private.
const PRIVATE_THEN: &str = "ses_then";

/// An exchange at `place`, `ago` ms old: what was written, and the reply if it has one.
fn said(r: &Rig, (place, ses, ago): (&str, &str, u64), by: By, ask: Node, reply: Option<&str>) {
    let (at, turn) = (now_unix_ms() - ago, crate::new_id("trn"));
    let mut frame: Vec<NewRecord> = Vec::new();
    let ask = Node {
        created_at_ms: at,
        session_id: ses.into(),
        ..ask
    };
    let him = matches!(by, By::Him(_));
    if let By::Him(surface) = by {
        frame.push(marked(&ask.id, place, surface, him));
    } else if let By::Other = by {
        frame.push(marked(&ask.id, place, "discord", him));
    }
    let body = |t: &str| {
        serde_json::from_value(json!({"kind": "assistant_message", "model": "m", "provider": "p",
            "blocks": [{"type": "thinking", "thinking": "a thought"}, {"type": "text", "text": t}]}))
        .unwrap()
    };
    let reply = reply.map(|t| Node {
        created_at_ms: at + 1,
        ..Node::assistant(ses, &turn, 0, body(t))
    });
    frame.extend(
        [Some(&ask), reply.as_ref()]
            .into_iter()
            .flatten()
            .map(|n| n.record().unwrap()),
    );
    let ex = Exchange {
        turn_id: turn.clone(),
        session_id: ses.into(),
        place: place.into(),
        private: place != ROOM || ses == PRIVATE_THEN,
        opened_by: Opener::Message,
        person: him.then(|| OWNER.into()),
        start_ms: at,
        end_ms: Some(at + 1),
        ask: Some(ask.id.clone()),
        reply: reply.map(|n| n.id),
        messages: vec![ask.id],
        stop: None,
        rebuilt: false,
    };
    frame.push(exchange_record(&ex).unwrap());
    frame.extend(touch(Root::Place(place), &turn, ses, at));
    if him {
        frame.extend(touch(Root::Person(OWNER), &turn, ses, at));
    }
    r.core.store.append(&frame).unwrap();
}

fn marked(node: &str, place: &str, surface: &str, him: bool) -> NewRecord {
    mark_record(&OwnerMark {
        node: node.into(),
        in_person: him,
        owner_handle: None,
        peer: if surface == "discord" {
            Peer::Transport
        } else {
            Peer::Person
        },
        agent: None,
        surface: surface.into(),
        place: place.into(),
        arrived_session: "ses_a".into(),
        ran_session: "ses_a".into(),
        author: Some(if him { "discord:42" } else { "discord:9" }.into()),
        at_ms: 1,
    })
    .unwrap()
}

fn words(text: &str) -> Node {
    Node::user("ses_a", None, "someone", text)
}

fn bound() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let r = rig_parts(dir, |_| {}, |p| p.secrets = crate::tests_judge::board());
    let place = |target: &str, name: &str| BoundPlace {
        target: target.into(),
        name: name.into(),
        ..BoundPlace::default()
    };
    r.core
        .runner
        .place_rule
        .bind(vec![place(DM, "DM @ana"), place(ROOM, "#harbor")]);
    r
}

fn listed(r: &Rig, private: bool) -> Vec<String> {
    let l = r.core.place_list(private).unwrap();
    l.places
        .iter()
        .map(|p| {
            format!(
                "{} {} {}: {}",
                p.name,
                p.session,
                if p.yours { "you" } else { "he" },
                p.line
            )
        })
        .collect()
}

#[tokio::test]
async fn a_place_is_listed_once_with_his_or_theseuss_last_line_and_a_stale_one_is_not() {
    let r = bound();
    said(
        &r,
        (ROOM, "ses_r", 8 * DAY),
        By::Him("discord"),
        words("old"),
        Some("gone by"),
    );
    assert_eq!(
        listed(&r, true),
        Vec::<String>::new(),
        "nothing in seven days"
    );
    said(
        &r,
        (DM, "ses_d", 9000),
        By::Him("discord"),
        words("hi"),
        Some("First.\n\n# Done.\n```"),
    );
    // A wake's own words are the harness's: a turn of it that said nothing leaves the place as it was.
    let wake = Node::relayed("ses_d", None, Origin::Harness, "wake:1", "wake up");
    said(&r, (DM, "ses_d", 8000), By::Nobody, wake, None);
    said(
        &r,
        ("local:/w", "ses_1", 7000),
        By::Him("web"),
        words("one"),
        Some("1"),
    );
    said(
        &r,
        ("local:/v", "ses_2", 6000),
        By::Him("web"),
        words("two"),
        None,
    );
    said(
        &r,
        ("local:/w", "ses_3", 5000),
        By::Him("cli"),
        words("look\nat this"),
        None,
    );
    // What Theseus says there later, with nobody asking, is the terminal's last line.
    said(
        &r,
        ("local:/w", "ses_3", 4000),
        By::Nobody,
        words("the job ended"),
        Some("It is built."),
    );
    assert_eq!(
        listed(&r, true),
        [
            "The terminal ses_3 he: It is built.",
            "The web ses_2 you: two",
            "DM @ana ses_d he: Done."
        ]
    );
}

#[tokio::test]
async fn another_persons_words_are_not_his_and_a_picture_alone_says_so() {
    let r = bound();
    let picture = serde_json::from_value::<Attachment>(json!({"name": "a.png",
        "content": {"kind": "image", "digest": "d", "width": 1, "height": 1}}))
    .unwrap();
    let sent = Node::user_with("ses_r", None, "someone", "", vec![picture]);
    said(&r, (ROOM, "ses_r", 9000), By::Him("discord"), sent, None);
    said(&r, (ROOM, "ses_r", 8000), By::Other, words("me too"), None);
    said(
        &r,
        (DM, "ses_d", 7000),
        By::Him("discord"),
        words("only for you"),
        None,
    );
    assert_eq!(
        listed(&r, true),
        [
            "DM @ana ses_d you: only for you",
            "#harbor ses_r you: a picture"
        ]
    );
    assert_eq!(
        listed(&r, false),
        ["#harbor ses_r you: a picture"],
        "a surface that reads nothing private"
    );
    // The channel is shared now; what was said in it while it was private is not for such a surface.
    said(
        &r,
        (ROOM, PRIVATE_THEN, 10),
        By::Him("discord"),
        words("before"),
        None,
    );
    assert_eq!(listed(&r, true).len(), 2);
    assert_eq!(listed(&r, false), ["#harbor ses_r you: a picture"]);
}

#[tokio::test]
async fn a_value_of_the_vault_is_masked_in_the_line() {
    let r = bound();
    let key = "the key is jev-test-key-0123456789, keep it";
    said(
        &r,
        (DM, "ses_d", 9000),
        By::Him("discord"),
        words(key),
        None,
    );
    let line = listed(&r, true).remove(0);
    assert!(
        line.contains("the key is") && !line.contains("0123456789"),
        "{line}"
    );
}

/// The read costs what the last line does, however much was said before it.
#[tokio::test]
async fn a_long_stream_is_not_walked() {
    let r = bound();
    for i in 0..400 {
        said(
            &r,
            (DM, "ses_d", 1_000_000 - i),
            By::Him("discord"),
            words("hi"),
            Some("ho"),
        );
    }
    let before = theseus_store::records_read_here();
    assert_eq!(listed(&r, true), ["DM @ana ses_d he: ho"]);
    let read = theseus_store::records_read_here() - before;
    assert!(read < 500, "{read} records");
}
