//! `http.request` (issue 65) on the run form's rules: the item is remembered by name before a key
//! can leave, so a start holds its value again and every exit masks it; a record that cannot be
//! read sends nothing; a turn the owner did not type asks; a value the board holds for Theseus at
//! run time is a key Theseus runs on. What is checked is what LEAVES: the model's requests, the
//! courier and the push line.

use std::sync::Arc;

use serde_json::json;

use super::tests_once_exits::leaves;
use super::tests_request::{
    call, last, notes, read_vault, rig_req, rig_req_with, rig_typed, serve, Req, RUNS_ON_WORDS,
    VALUE,
};
use crate::config::WebToolsConfig;
use crate::content::OutsideMode;
use crate::node::ResultStatus;
use crate::secrets::look::tests::stub;

/// The board's entries a start held for remembered items.
fn held_again(r: &crate::config_change::tests::Rig) -> Vec<String> {
    r.core
        .secrets
        .states()
        .keys()
        .filter(|k| k.starts_with(super::used::HANDLE))
        .cloned()
        .collect()
}

/// The service echoes the key. What leaves holds no value, before a restart and after one that
/// reads the remembered item again; the start holds it, so the model's next request, the courier
/// and the push line mask it.
#[tokio::test]
async fn what_leaves_holds_no_key_before_and_after_a_restart() {
    let o = rig_req().await;
    let sid = o.r.session();
    o.r.steps(
        &sid,
        vec![(
            "http_request",
            call(o.server.port, "GET", "/echo", json!({})),
        )],
    )
    .await;
    let (status, text) = last(&o.r, &sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(!leaves(&o.r, &sid).contains(VALUE), "the value left");
    let Req {
        r, server, vault, ..
    } = o;
    let r = r.restart(|_, _| {});
    r.core.tools.look.set_vault(Arc::new(stub(&vault, "ok")));
    r.core.hold_vault_used().await;
    r.owner_types();
    assert_eq!(
        held_again(&r).len(),
        1,
        "the item was remembered and held again"
    );
    r.says("anything new?");
    r.run_turn(&sid).await;
    assert!(
        !leaves(&r, &sid).contains(VALUE),
        "the value left after a restart"
    );
    drop(server);
}

/// A record of the used items that cannot be read is not taken for an empty list: the item is not
/// remembered, so nothing is sent.
#[tokio::test]
async fn an_unreadable_record_sends_nothing() {
    let o = rig_req().await;
    o.r.core
        .store
        .put_meta(super::used::KEY, &json!("not a list"))
        .unwrap();
    let sid = o.r.session();
    o.r.steps(
        &sid,
        vec![(
            "http_request",
            call(o.server.port, "GET", "/v1/things", json!({})),
        )],
    )
    .await;
    let (status, text) = last(&o.r, &sid, "p1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("could not note this item"), "{text}");
    assert!(o.server.seen().is_empty(), "nothing sent");
    assert!(notes(&o.r).is_empty());
}

/// A turn whose input `turn.submit` did not judge the owner's own typing (a job's, an agent's)
/// asks first, with nothing read.
#[tokio::test]
async fn a_turn_the_owner_did_not_type_asks() {
    let server = serve().await;
    let web = crate::web::tests::web(server.port, WebToolsConfig::default(), true);
    let o = rig_typed(server, web, OutsideMode::default(), false, |_| {});
    let sid = o.r.session();
    o.r.steps(
        &sid,
        vec![(
            "http_request",
            call(o.server.port, "GET", "/v1/things", json!({})),
        )],
    )
    .await;
    let asked = o.r.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].reason.contains(super::once::NOT_BEGUN),
        "{}",
        asked[0].reason
    );
    assert!(!read_vault(&o), "nothing read before the answer");
    assert!(o.server.seen().is_empty());
}

/// A value the board holds for Theseus at run time (a signed-in server's token), copied into a
/// vault item, is a key Theseus runs on: not sent.
#[tokio::test]
async fn a_key_theseus_holds_at_run_time_is_not_sent() {
    let o = rig_req().await;
    o.r.core.secrets.hold(
        "mcp-oauth:lantern",
        crate::secrets::Secret::new(VALUE.into()),
    );
    let sid = o.r.session();
    o.r.steps(
        &sid,
        vec![(
            "http_request",
            call(o.server.port, "GET", "/v1/things", json!({})),
        )],
    )
    .await;
    let (status, text) = last(&o.r, &sid, "p1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains(RUNS_ON_WORDS), "{text}");
    assert!(o.server.seen().is_empty());
}

/// A configured secret under a name that looks like one a run form's hold has, or with a `:`, is
/// still a key Theseus runs on: its value, copied into another item, is not sent. So is one held
/// under a run-time name, though the settings have an entry of a like name.
#[tokio::test]
async fn a_settings_name_with_a_colon_hides_no_key() {
    for name in [
        "vault-use:mine",
        "vault-used:0",
        "vault-used:mine",
        "main:model",
    ] {
        let o = rig_req_with(OutsideMode::default(), true, move |c| {
            c.secrets
                .insert(name.into(), "op://Dock/Other/credential".into());
            c.model.api_key_secret = name.into();
        })
        .await;
        o.r.core
            .secrets
            .hold(name, crate::secrets::Secret::new(VALUE.into()));
        let sid = o.r.session();
        let c = call(o.server.port, "GET", "/v1/things", json!({}));
        o.r.steps(&sid, vec![("http_request", c)]).await;
        let (status, text) = last(&o.r, &sid, "p1");
        assert_eq!(status, ResultStatus::Error, "{name}: {text}");
        assert!(text.contains(RUNS_ON_WORDS), "{name}: {text}");
        assert!(o.server.seen().is_empty(), "{name}");
    }
}

/// A settings file that is there and cannot be read may give the item to anything: not sent.
#[tokio::test]
async fn an_unreadable_settings_file_sends_nothing() {
    for what in ["gone", "malformed"] {
        let o = rig_req().await;
        let file = o.r.core.tools.config_change.file.clone().unwrap();
        match what {
            "gone" => std::fs::remove_file(&file).unwrap(),
            _ => std::fs::write(&file, "[github\n").unwrap(),
        }
        let sid = o.r.session();
        let c = call(o.server.port, "GET", "/v1/things", json!({}));
        o.r.steps(&sid, vec![("http_request", c)]).await;
        let (status, text) = last(&o.r, &sid, "p1");
        assert_eq!(status, ResultStatus::Error, "{what}: {text}");
        assert!(o.server.seen().is_empty(), "{what}");
    }
}

/// The owner's yes covers what was there when he gave it: outside text written after it stops the request, with nothing
/// read from the vault. A label that an item was given meanwhile stops nothing (build 316).
#[tokio::test]
async fn a_yes_does_not_cover_what_came_after_it() {
    for later in ["nothing", "a label", "outside text"] {
        let o = rig_req().await;
        let r = &o.r;
        let sid = r.session();
        let c = call(o.server.port, "DELETE", "/v1/things", json!({}));
        r.steps(&sid, vec![("http_request", c)]).await;
        let asks = r.asked();
        assert_eq!(asks.len(), 1, "{asks:?}");
        r.core
            .confirm_action(&asks[0].correlation_id, true, None, "cli")
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        match later {
            "a label" => {
                let nodes = r.core.store.session_nodes(&sid).unwrap();
                let node = nodes[0].1.id.clone();
                let label = crate::content::deterministic::label(
                    crate::content::Flag::Injection,
                    &node,
                    crate::content::ItemKind::PersonMessage,
                    "a page".into(),
                    theseus_protocol::now_unix_ms(),
                );
                (r.core.runner.judge).land_deterministic(&sid, vec![(label, 1)]);
            }
            "outside text" => {
                let nodes = r.core.store.session_nodes(&sid).unwrap();
                let turn = nodes.iter().rev().find_map(|(_, n)| n.turn_id.clone());
                let body = crate::node::Body::ToolResult {
                    tool_use_id: "tu_page".into(),
                    tool: "http.fetch".into(),
                    status: ResultStatus::Ok,
                    is_error: false,
                    content: "a page's words".into(),
                    correlation_id: None,
                    bytes_total: 0,
                    truncated: false,
                    full_ref: None,
                    duration_ms: None,
                    late: false,
                    meta: serde_json::Value::Null,
                    image: None,
                    external: Some(theseus_tools::External {
                        url: "https://example.invalid/tides".into(),
                    }),
                    payload: None,
                    parts: Vec::new(),
                };
                let n = crate::node::Node::tool_result(&sid, turn.as_deref(), Some(0), body);
                r.core.store.append(&[n.record().unwrap()]).unwrap();
            }
            _ => {}
        }
        r.try_continue(&sid).await.unwrap();
        let (status, text) = last(r, &sid, "p1");
        let ran = later != "outside text";
        assert_eq!(status == ResultStatus::Ok, ran, "{later}: {text}");
        assert_eq!(read_vault(&o), ran, "{later}");
        assert_eq!(o.server.seen().len(), usize::from(ran), "{later}");
    }
}

/// A request that waited for the owner's yes runs in a turn of its own. The note of the key's use names the item that
/// was in front of the model when it asked, not what stands there now.
#[tokio::test]
async fn an_approved_requests_note_names_what_was_in_front_of_it_when_it_was_made() {
    let o = rig_req().await;
    let r = &o.r;
    let (sid, _) = crate::config_change::tests_hold::with_a_labelled_item(r).await;
    let c = call(o.server.port, "DELETE", "/v1/things", json!({}));
    r.steps(&sid, vec![("http_request", c)]).await;
    let asks = r.asked();
    assert_eq!(asks.len(), 1, "a DELETE asks: {asks:?}");
    r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    r.try_continue(&sid).await.unwrap();
    let (status, text) = last(r, &sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let told = super::tests_request::notes(r);
    assert_eq!(told.len(), 1, "{told:?}");
    let named = "trying to steer it: someone else's message from `someone's message`.";
    assert!(told[0].contains(named), "{}", told[0]);
}

/// One answer asks for two calls and the first waits for the owner: the turn that his yes begins runs the second too.
/// Its card names what was in front of the model when it asked for both.
#[tokio::test]
async fn a_call_behind_an_approved_one_is_read_by_the_answer_that_made_it() {
    let o = rig_req().await;
    let r = &o.r;
    let (sid, _) = crate::config_change::tests_hold::with_a_labelled_item(r).await;
    let c = call(o.server.port, "DELETE", "/v1/things", json!({}));
    let change = json!({"changes": [{"path": "narrative", "value": true}],
                        "reason": "the owner asked"});
    r.batch_next(vec![("http_request", c), ("config_propose", change)]);
    r.run_turn(&sid).await;
    let asks = r.asked();
    assert_eq!(asks.len(), 1, "the first waits: {asks:?}");
    r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    let _ = r.try_continue(&sid).await.unwrap();
    let asks = r.asked();
    assert_eq!(asks.len(), 1, "the change's card: {asks:?}");
    let card = asks[0].input["question"].as_str().unwrap();
    assert!(card.contains("trying to steer it"), "{card}");
    assert!(!card.contains("could not be read"), "{card}");
}
