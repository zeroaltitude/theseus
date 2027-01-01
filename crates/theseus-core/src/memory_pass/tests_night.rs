//! The night's sort (issue 174, number 9) on the fake Jev: what an answer does to a thing memory took in, that nothing is
//! asked twice, that with no answer everything stays and the next night goes on, and which notes are asked about.

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, FakeMode, Scripted as Jev};
use theseus_protocol::import::{ImportEpisodesParams, ImportLine};
use theseus_protocol::now_unix_ms;
use theseus_store::kinds;

use super::{Sorted, SORTED_TO};
use crate::config_change::tests_wall::mark_of;
use crate::exchange::OwnerMark;
use crate::fact::memory::{scope, sorted_key, MemoryGated, MemoryLabeled, Seen};
use crate::graph::Edge;
use crate::import::{episode, notes::Gate, notes_dir, write};
use crate::memory_pass::tests::reply;
use crate::node::Node;
use crate::rpc::Core;
use crate::tests_judge::{rig_with, warm, Rig};

const SID: &str = "ses_heron";

fn rig(jev: &FakeJev) -> Rig {
    let r = rig_with(vec![], Some(jev), |_| {});
    warm(&r.core);
    r
}

/// `n` as the pass after a turn wrote it down, the gate having seen `near` beside it.
fn took_in(c: &Core, n: &Node, body: &str, near: &[(&str, f64)]) {
    let labeled = MemoryLabeled {
        node_id: &n.id,
        position: 1,
        body,
        about: &[],
        external: false,
        entities_unavailable: None,
    };
    let seen: Vec<Seen> = (near.iter())
        .map(|(id, cosine)| Seen {
            node_id: (*id).into(),
            session_id: "ses_old".into(),
            kind: "user_message".into(),
            cosine: *cosine,
        })
        .collect();
    let gated = MemoryGated {
        node_id: &n.id,
        decision: "store",
        to: None,
        neighbours: &seen,
        science: "baseline@test",
        merge_cosine: 0.92,
        supersede_cosine: 0.75,
        why: None,
    };
    let mut rows = vec![n.record().unwrap()];
    for mut r in [
        crate::fact::row(&labeled, Some(SID), None).unwrap(),
        crate::fact::row(&gated, Some(SID), None).unwrap(),
    ] {
        r.key = Some(n.id.clone());
        rows.push(r.scoped(&scope(SID)));
    }
    c.store.append(&rows).unwrap();
}

/// The owner's message, by its mark.
fn said(c: &Core, text: &str) -> Node {
    by(c, true, text)
}

/// A message typed by the owner himself, or by somebody else in a shared place.
fn by(c: &Core, owner: bool, text: &str) -> Node {
    let n = Node::user(SID, Some("trn_1"), "web", text);
    let mark = OwnerMark {
        node: n.id.clone(),
        ..mark_of(100_000_000_000_000_001, owner)
    };
    c.store
        .append(&[crate::exchange::mark_record(&mark).unwrap()])
        .unwrap();
    n
}

/// What the night said of `id`.
fn sorted(c: &Core, id: &str) -> Option<Value> {
    let r = c.store.ledger_by_key(&sorted_key(id)).unwrap()?;
    Some(r.decode::<crate::ledger::LedgerRow>().unwrap().data)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_judge_says_is_kept_let_go_or_set_right_once() {
    let jev = FakeJev::start().unwrap();
    let r = rig(&jev);
    let c = &r.core;
    let rule = said(c, "Whenever a gauge fails, call the harbour office first.");
    let ack = said(c, "ok thanks");
    let fix = said(c, "The pilot comes on Thursday, I told you the wrong day.");
    let answer = reply(SID, "trn_1", "The south gauge only checks the north one.");
    let unsure = said(c, "Use the blue one for this chart.");
    let output = said(c, "41 rows");
    took_in(c, &rule, "user_message", &[]);
    took_in(c, &ack, "user_message", &[("msg_old_b", 0.99)]);
    took_in(
        c,
        &fix,
        "user_message",
        &[("msg_old_a", 0.80), ("msg_old_b", 0.40)],
    );
    took_in(c, &answer, "assistant_message", &[("msg_old_a", 0.80)]);
    took_in(c, &unsure, "user_message", &[]);
    took_in(c, &output, "tool_result", &[]);
    for (q, p) in [
        ("keeps.1", 0.95),
        ("keeps.2", 0.04),
        ("keeps.3", 0.90),
        ("corrects.3", 0.93),
        ("keeps.4", 0.92),
        // A reply's word that it sets something right ends nothing: only the person's does.
        ("corrects.4", 0.97),
        ("keeps.5", 0.55),
        ("corrects", 0.03),
    ] {
        jev.script(q, Jev::Noul(p));
    }
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!(
        got,
        Sorted {
            asked: 5,
            high: 2,
            floor: 1,
            corrected: 1,
            stopped: false
        }
    );
    let durability = |n: &Node| sorted(c, &n.id).unwrap()["durability"].clone();
    assert_eq!(durability(&rule), "high");
    assert_eq!(durability(&ack), "floor");
    assert_eq!(durability(&fix), "high");
    assert_eq!(durability(&answer), "medium", "only his words stay at hand");
    assert_eq!(durability(&unsure), "medium", "unsure");
    assert_eq!(
        sorted(c, &output.id),
        None,
        "a tool's result is not asked about"
    );
    assert_eq!(sorted(c, &fix.id).unwrap()["corrects"], "msg_old_a");
    let edges: Vec<(String, String)> = (c.store)
        .scope_after(&Edge::scope_into("msg_old_a"), 0)
        .unwrap()
        .into_iter()
        .filter(|r| r.kind == kinds::EDGE)
        .map(|r| r.decode::<Edge>().unwrap())
        .map(|e| (e.kind, e.from))
        .collect();
    assert_eq!(edges, [("supersedes".to_string(), fix.id.clone())]);
    // One call, which says who said what; and the next night asks nothing again.
    let seen = jev.seen();
    assert_eq!(seen.len(), 1);
    let state = seen[0].body["state"].to_string();
    assert!(state.contains("the person: ok thanks"), "{state}");
    assert!(state.contains("the assistant: The south gauge"), "{state}");
    let again = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!(again, Sorted::default());
    assert_eq!(jev.seen().len(), 1);
}

/// The gate's own nearness decides which older thing a sure correction ends: one just under it ends nothing, and one so near
/// that the day called it the same is ended too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_ends_what_is_near_enough_and_nothing_further() {
    let jev = FakeJev::start().unwrap();
    let r = rig(&jev);
    let c = &r.core;
    let far = said(c, "No, the ferry is the blue one.");
    let near = said(c, "Not eight: the pilot comes at nine.");
    took_in(c, &far, "user_message", &[("msg_old_a", 0.70)]);
    took_in(c, &near, "user_message", &[("msg_old_b", 0.954)]);
    jev.script("keeps", Jev::Noul(0.9));
    jev.script("corrects", Jev::Noul(0.95));
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!((got.asked, got.corrected), (2, 1));
    assert_eq!(sorted(c, &far.id).unwrap()["corrects"], Value::Null);
    assert_eq!(sorted(c, &near.id).unwrap()["corrects"], "msg_old_b");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_answer_everything_stays_and_the_next_night_goes_on() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Down);
    let r = rig(&jev);
    let c = &r.core;
    let nodes: Vec<Node> = (0..10)
        .map(|i| said(c, &format!("Berth {i} is Wren's.")))
        .collect();
    for n in &nodes {
        took_in(c, n, "user_message", &[]);
    }
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!((got.asked, got.stopped), (0, true));
    // Health goes on saying up to when it is sorted: here a day back, where the first night began to look.
    let before = c.memory_health().sorted_ms.unwrap();
    assert!(
        before + 86_000_000 < now_unix_ms(),
        "a night that stopped sorted nothing"
    );
    assert!(nodes.iter().all(|n| sorted(c, &n.id).is_none()));
    jev.set_mode(FakeMode::Up);
    jev.script("keeps", Jev::Noul(0.9));
    // The next night, a day and more after these were taken in.
    let got = c.sort_memory(now_unix_ms() + 90_000_000).await.unwrap();
    assert_eq!((got.asked, got.high, got.stopped), (10, 10, false));
    assert_eq!(jev.seen().len(), 2, "eight things a call");
    assert!(c.store.get_meta::<u64>(SORTED_TO).unwrap().is_some());
    let done = c.memory_health().sorted_ms.unwrap();
    assert!(
        now_unix_ms() - done < 60_000,
        "and this one came to its end"
    );
    jev.set_mode(FakeMode::Down);
    took_in(c, &said(c, "Berth 11 is free."), "user_message", &[]);
    assert!(c.sort_memory(now_unix_ms()).await.unwrap().stopped);
    assert_eq!(
        c.memory_health().sorted_ms,
        Some(done),
        "one that stopped moves no mark"
    );
}

/// Another person's word in a shared place is never kept at hand and ends nothing of the owner's; what was withdrawn is
/// not asked about; and what is withdrawn while the judge reads it gets no answer written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owners_words_stand_and_nothing_withdrawn_is_asked_about() {
    let jev = FakeJev::start().unwrap();
    let r = rig(&jev);
    let c = &r.core;
    let guest = by(c, false, "No, the pilot comes on Friday.");
    let gone = said(c, "The pilot comes on Saturday.");
    took_in(c, &guest, "user_message", &[("msg_old_a", 0.85)]);
    took_in(c, &gone, "user_message", &[("msg_old_a", 0.85)]);
    c.runner.memory.labeled(&c.store).unwrap();
    c.runner.memory.labeled_now(&gone.id, "wrong");
    jev.script("keeps", Jev::Noul(0.95));
    jev.script("corrects", Jev::Noul(0.95));
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!((got.asked, got.high, got.corrected), (1, 0, 0), "{got:?}");
    let state = jev.seen()[0].body["state"].to_string();
    assert!(state.contains("somebody else: No, the pilot"), "{state}");
    assert!(!state.contains("Saturday"), "{state}");
    assert_eq!(sorted(c, &guest.id).unwrap()["durability"], "medium");
    assert_eq!(sorted(c, &gone.id), None);
}

/// Eight things too long for one call: what did not fit is asked about in the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_does_not_fit_in_a_call_is_asked_about_in_the_next() {
    let jev = FakeJev::start().unwrap();
    let r = rig(&jev);
    let c = &r.core;
    let nodes: Vec<Node> = (0..8)
        .map(|i| said(c, &format!("{i} {}", "\u{1F6A2}".repeat(1200))))
        .collect();
    for n in &nodes {
        took_in(c, n, "user_message", &[]);
    }
    jev.script("keeps", Jev::Noul(0.9));
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!((got.asked, got.stopped), (8, false));
    assert_eq!(jev.seen().len(), 2);
    assert!(nodes.iter().all(|n| sorted(c, &n.id).is_some()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_imported_note_is_asked_about_and_a_partners_is_not() {
    let jev = FakeJev::start().unwrap();
    let r = rig(&jev);
    let c = &r.core;
    let line = |rel: &str, text: &str, sensitivity: &str| {
        let n = notes_dir::Note {
            rel: rel.into(),
            text: text.into(),
            mtime_ms: 1_765_670_400_000,
        };
        let mut v = notes_dir::episode(&n, "notes-test");
        v["labels"]["sensitivity"] = json!(sensitivity);
        v["hash"] = json!(episode::hash_of(&v));
        (v["episode_id"].as_str().unwrap().to_string(), v.to_string())
    };
    let ours = line(
        "hosts.md",
        "quay: the web server. mill: the mail server.",
        "company-confidential",
    );
    let theirs = line(
        "kestrel.md",
        "Kestrel wants the draft by June.",
        "partner-confidential",
    );
    let p = ImportEpisodesParams {
        file: "notes".into(),
        lines: vec![
            ImportLine {
                line: 1,
                text: ours.1,
            },
            ImportLine {
                line: 2,
                text: theirs.1,
            },
        ],
        ..Default::default()
    };
    let cuts = c.tools.scrubber.cuts();
    let b =
        write::import_batch_gated(&c.store, &p, "cli", || false, (&Gate::open(), &cuts)).unwrap();
    assert_eq!(b.result.imported, 2, "{:?}", b.result);
    jev.script("keeps", Jev::Noul(0.9));
    let got = c.sort_memory(now_unix_ms()).await.unwrap();
    assert_eq!((got.asked, got.high), (1, 1));
    let state = jev.seen()[0].body["state"].to_string();
    assert!(
        state.contains("an agent's note: quay: the web server"),
        "{state}"
    );
    assert!(!state.contains("Kestrel"), "{state}");
    let node = |id: &str| {
        let sid = crate::import::session_id_of(id);
        c.store.first_node(&sid).unwrap().unwrap().1.id
    };
    assert_eq!(sorted(c, &node(&ours.0)).unwrap()["durability"], "high");
    assert_eq!(sorted(c, &node(&theirs.0)), None);
}
