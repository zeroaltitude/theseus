//! One key for one turn and one label (issue 44): a `label:<flag>` touch is keyed at its turn's own time (the
//! UUIDv7 the runner minted the turn's id with), whatever path its frame took. The message's label and the reply's, of
//! the same flag, share it; a label landed before the exchange is stored has it too; a frame the log kept while its
//! append failed is indexed when the store is opened again. Each leaves the turn one key, and a label's page lists the
//! exchange once.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_protocol::{method, SessionKind};

use crate::approval::Surface;
use crate::content::{deterministic, Flag, ItemKind};
use crate::exchange::{self, Root, TOUCH_PREFIX};
use crate::item_labels;
use crate::node::{Body, Node};
use crate::rpc::Core;
use crate::session::SessionRecord;
use crate::store::Store;
use crate::tests_inbound::inbound_only;
use crate::tests_judge::{rig_on, texts, Rig};

fn rig() -> Rig {
    rig_on(texts(4), None, inbound_only)
}

fn session(c: &Core) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    c.store.put_session(&r.session_id, &r).unwrap();
    r.session_id
}

/// The turn's message and its last reply, by node id, and the turn's id.
fn message_and_reply(c: &Core, sid: &str) -> (String, String, String) {
    let nodes = c.store.transcript(sid).unwrap();
    let message = (nodes.iter())
        .find(|(_, n)| matches!(n.body, Body::UserMessage { .. }))
        .map(|(_, n)| n.clone())
        .expect("a message");
    let reply = (nodes.iter().rev())
        .find(|(_, n)| matches!(n.body, Body::AssistantMessage { .. }))
        .map(|(_, n)| n.id.clone())
        .expect("a reply");
    (message.id, reply, message.turn_id.expect("its turn"))
}

/// Lands `confidential` on `node`, as a source with no model does.
async fn land(c: &Arc<Core>, sid: &str, node: &str, kind: ItemKind) {
    let label = deterministic::label(Flag::Confidential, node, kind, "a source".into(), 1);
    let (core, s) = (c.clone(), sid.to_string());
    tokio::task::spawn_blocking(move || core.runner.judge.land_deterministic(&s, vec![(label, 1)]))
        .await
        .unwrap();
}

/// Whether `node`'s record holds `confidential`.
fn holds(store: &Store, node: &str) -> bool {
    let item = item_labels::read(store, node).unwrap();
    item.is_some_and(|i| i.raised.iter().any(|l| l.flag == Flag::Confidential))
}

/// The times of `turn`'s keys under `flag`'s root, oldest first.
fn keys(store: &Store, flag: Flag, turn: &str) -> Vec<u64> {
    let root = item_labels::touch_root(flag);
    let mut at: Vec<u64> = (exchange::newest(store, Root::Thing(&root), 64)
        .unwrap()
        .into_iter())
    .filter(|t| t.exchange == turn)
    .map(|t| t.at_ms)
    .collect();
    at.sort_unstable();
    at
}

/// The store at `dir`, opened again once the core that held it is gone.
async fn reopened(dir: &std::path::Path) -> Store {
    for _ in 0..50 {
        if let Ok(s) = Store::open(dir) {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Store::open(dir).unwrap()
}

/// KEY: a label on the turn's message and one of the same flag on its reply. The turn holds ONE key of the label, at
/// its turn's time, and the label's page lists the exchange once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_message_and_reply_labels_of_one_flag_share_one_key() {
    let r = rig();
    let c: &Arc<Core> = &r.core;
    let sid = session(c);
    crate::test_support::turn(c, &sid, "the kelp numbers for March").await;
    let (message, reply, turn) = message_and_reply(c, &sid);
    land(c, &sid, &message, ItemKind::OperatorMessage).await;
    land(c, &sid, &reply, ItemKind::Reply).await;
    assert!(holds(&c.store, &message) && holds(&c.store, &reply));
    let at = crate::id_ms(&turn).expect("a live turn's id is a UUIDv7");
    assert_eq!(keys(&c.store, Flag::Confidential, &turn), [at]);
    let page = crate::tests_mcp_memory::rpc(
        c,
        Surface::Cli,
        method::HISTORY_READ,
        json!({"label": "confidential"}),
    )
    .await
    .unwrap();
    let handles: Vec<&str> = (page["lines"].as_array().unwrap().iter())
        .map(|l| l["handle"].as_str().unwrap())
        .collect();
    assert_eq!(handles, [turn.as_str()], "{page}");
}

/// KEY: a message's label, landed before its exchange is stored, whose frame the log keeps while its append fails;
/// it is landed again (the retry), and the store is opened again, which indexes the kept frame. One key of the label,
/// at the turn's time, and the label's record beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_label_frame_the_log_kept_leaves_one_key_after_the_retry_and_a_reopen() {
    let r = rig();
    let c: &Arc<Core> = &r.core;
    let sid = session(c);
    let turn = crate::new_id("trn");
    let node = Node::user(&sid, Some(&turn), "cli", "the kelp numbers for March");
    c.store.append(&[node.record().unwrap()]).unwrap();
    let root = format!(
        "{TOUCH_PREFIX}{}",
        Root::Thing(&item_labels::touch_root(Flag::Confidential)).key()
    );
    c.store.retain_plain_frame(move |rows| {
        (rows.iter()).any(|x| x.key.as_deref().is_some_and(|k| k.starts_with(&root)))
    });
    land(c, &sid, &node.id, ItemKind::OperatorMessage).await;
    assert!(
        !holds(&c.store, &node.id),
        "the first frame is in the log alone"
    );
    land(c, &sid, &node.id, ItemKind::OperatorMessage).await;
    assert!(holds(&c.store, &node.id));
    let dir = c.store.dir().to_path_buf();
    let Rig { core, .. } = r;
    drop(core);
    let store = reopened(&dir).await;
    let at = crate::id_ms(&turn).expect("a turn's id is a UUIDv7");
    assert_eq!(keys(&store, Flag::Confidential, &turn), [at]);
    assert!(holds(&store, &node.id));
}
