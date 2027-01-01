//! The courier is an exit (theseus-gyjyo R7b): a value the vault resolved is
//! replaced by its name in what a place is sent, as a post, an edit, and a
//! live stream's text; a string that only looks like a key is sent as it is;
//! and `[privacy] redact_outbound = false` sends the value as written.

use std::time::Instant;

use theseus_core::secrets::{Secret, SecretBoard};
use theseus_sim::fake_discord::FakeDiscord;

use super::notice_card::mask_card;
use super::tests_bound::{upsert, CHANNEL};
use super::*;
use crate::render::NoticeCard;

const VALUE: &str = "vault-token-4c8e1f7a92b3";
/// Looks exactly like a key, and the vault never held it.
const LOOKALIKE: &str = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";

fn lane(dir: &std::path::Path, fake: &FakeDiscord, redact: bool) -> Lane {
    let secrets = SecretBoard::new(["courier_token".to_string()], Instant::now());
    secrets.publish(
        [("courier_token".to_string(), Ok(Secret::new(VALUE.into())))].into(),
        "fake",
    );
    let core = crate::runtime::tests::core_with(dir, secrets, |c| {
        c.discord.rest_proxy = Some(fake.addr.clone());
        c.privacy.redact_outbound = redact;
    });
    let shared = crate::runtime::shared_for_tests(&core);
    Lane::new(
        shared,
        format!("discord:channel:{CHANNEL}"),
        "channel",
        "#harbor".into(),
        Some(CHANNEL),
        None,
    )
}

fn post(key: &str, content: &str) -> Write {
    Write {
        key: key.into(),
        channel: CHANNEL,
        content: content.into(),
        buttons: Buttons::Keep,
        reply_to: None,
        message: None,
        mentions: vec![],
        ping: false,
    }
}

fn last(fake: &FakeDiscord) -> String {
    fake.messages(CHANNEL).pop().expect("a message").content
}

/// A post, the edit of it, and a live stream's text each go out with the
/// value replaced by its name, and the lookalike as it was.
#[tokio::test]
async fn a_vault_value_leaves_as_its_name_in_a_post_an_edit_and_a_stream() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    lane.write(&post("k:post", &format!("token {VALUE}, key {LOOKALIKE}")))
        .await
        .unwrap();
    let want = format!("token [redacted:courier_token], key {LOOKALIKE}");
    assert_eq!(last(&fake), want, "the post");
    lane.write(&post("k:post", &format!("again {VALUE}")))
        .await
        .unwrap();
    assert_eq!(last(&fake), "again [redacted:courier_token]", "the edit");
    lane.take(upsert("turn_1:L0:p0", &format!("streaming {VALUE}")));
    lane.apply_live().await;
    assert_eq!(
        last(&fake),
        "streaming [redacted:courier_token]",
        "the stream"
    );
    let everything: String = fake
        .messages(CHANNEL)
        .iter()
        .map(|m| m.content.clone())
        .collect();
    assert!(!everything.contains(VALUE), "{everything}");
}

/// A value encoded in what a place is told (a probe row, a task report, a
/// tool's output the model quoted) leaves by name too: base64, percent-encoded
/// and JSON-escaped, each in a post.
#[tokio::test]
async fn an_encoded_vault_value_leaves_as_its_name() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    // `user:` and VALUE in base64, as a Basic header carries it.
    let basic = "dXNlcjp2YXVsdC10b2tlbi00YzhlMWY3YTkyYjM=";
    let percent = "vault-token-4c8e1f7a92b3"
        .bytes()
        .map(|c| format!("%{c:02X}"))
        .collect::<String>();
    for (i, (said, leaked)) in [
        (format!("Authorization: Basic {basic}"), basic.to_string()),
        (format!("GET /cb?token={percent}&n=1"), percent),
        (
            r#"{"token": "vault-token-4c8e1f7a92b3"}"#.replace('-', r"\u002d"),
            r"\u002d".into(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        lane.write(&post(&format!("k:enc{i}"), &said))
            .await
            .unwrap();
        let out = last(&fake);
        assert!(out.contains("[redacted:courier_token]"), "{said} -> {out}");
        assert!(!out.contains(&leaked), "{said} -> {out}");
    }
}

/// `redact_outbound = false`: the operator's choice, the value goes as written.
#[tokio::test]
async fn with_redact_outbound_off_the_value_is_sent_as_written() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, false);
    lane.write(&post("k:post", &format!("token {VALUE}")))
        .await
        .unwrap();
    assert_eq!(last(&fake), format!("token {VALUE}"));
}

/// A notice card names the call it is about: a vault value in its command line
/// or a field is replaced too, and a card without one is the same card.
#[tokio::test]
async fn a_notice_card_leaves_with_the_value_replaced() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let lane = lane(d.path(), &fake, true);
    let card = NoticeCard {
        title: "🔔 notified".into(),
        color: 0,
        description: format!("`proc.run` curl -H 'Authorization: {VALUE}' {LOOKALIKE}"),
        fields: vec![
            ("env".into(), format!("TOKEN={VALUE}")),
            ("cwd".into(), "/work".into()),
        ],
        ask: None,
    };
    let out = mask_card(&lane.shared.core.exits, &card);
    assert_eq!(
        out.description,
        format!("`proc.run` curl -H 'Authorization: [redacted:courier_token]' {LOOKALIKE}")
    );
    assert_eq!(
        out.fields[0],
        ("env".into(), "TOKEN=[redacted:courier_token]".into())
    );
    assert_eq!(out.fields[1], card.fields[1]);
    let plain = NoticeCard {
        description: "`fs.read` a.txt".into(),
        fields: vec![],
        ..card
    };
    assert_eq!(mask_card(&lane.shared.core.exits, &plain), plain);
}

#[tokio::test]
async fn question_choices_are_masked_before_button_clipping_on_create_and_edit() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    for (i, buttons) in [
        Buttons::Ask("q".into(), vec![format!("{}{}", "x".repeat(45), VALUE)]),
        Buttons::Card("q".into(), vec![VALUE.into()]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut w = post("k:choice", &format!("Choose {i}"));
        w.buttons = buttons;
        lane.write(&w).await.unwrap();
        let components = fake
            .messages(CHANNEL)
            .pop()
            .unwrap()
            .components_json
            .to_string();
        assert!(!components.contains("vault-token"), "{components}");
        assert!(components.contains("[redacted:"), "{components}");
    }
}

#[tokio::test]
async fn a_reply_masks_a_vault_value_before_message_splitting() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let text = format!("{}{}{}", "x".repeat(1890), VALUE, "x".repeat(500));
    let node = theseus_core::node::Node::assistant(
        "s",
        "turn_split",
        0,
        theseus_core::node::Body::AssistantMessage {
            blocks: vec![json!({"type": "text", "text": text})],
            model: "fake".into(),
            provider: "fake".into(),
            stop_reason: None,
            usage: Default::default(),
            cost_usd: None,
            catalog_version: None,
            request_id: None,
            correlation_id: None,
            compilation_id: None,
            request_digest: None,
            effort: None,
        },
    );
    lane.shared
        .core
        .store
        .append(&[node.record().unwrap()])
        .unwrap();
    let body = json!({"turn_id": "turn_split", "loops": [[0, node.id]]});
    let texts = lane.masked_reply_texts(&body);
    let plan = lane.reply(&body, CHANNEL, &texts, false);
    assert!(plan.writes.len() > 1);
    for w in &plan.writes {
        lane.write(w).await.unwrap();
    }
    let sent: String = fake
        .messages(CHANNEL)
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert!(sent.contains("[redacted:courier_token]"), "{sent}");
    assert!(
        !sent.contains(VALUE),
        "a split value must not be reconstructed"
    );
}

#[tokio::test]
async fn live_text_and_notice_summaries_mask_before_split_or_clip() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut renderer = lane.shared.renderer();
    renderer.on_notification(
        "turn.started",
        &json!({"session_id": "s", "turn_id": "turn_live"}),
    );
    let text = format!("{}{}{}", "x".repeat(1890), VALUE, "x".repeat(500));
    let ops = renderer.on_notification(
        "model.answered",
        &json!({"turn_id": "turn_live", "loop_index": 0, "text": text}),
    );
    for op in ops {
        lane.take(LaneMsg::Live(op));
    }
    lane.apply_live().await;
    let sent: String = fake
        .messages(CHANNEL)
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert!(sent.contains("[redacted:courier_token]"), "{sent}");
    assert!(!sent.contains(VALUE));
    let summary = format!("{}{}", "x".repeat(990), VALUE);
    let mut renderer =
        crate::render::Renderer::new(true).with_exits(lane.shared.core.exits.clone());
    let ops = renderer.on_notification(
        "policy.notified",
        &json!({"session_id": "s", "turn_id": "turn_live",
        "tool_use_id": "u1", "tool": "proc.run", "input": {"argv": ["true"]}, "summary": summary,
        "kind": "notify", "setting": "enforcement = notify", "rule": "notify"}),
    );
    let card = ops
        .into_iter()
        .find_map(|op| match op {
            Op::Notice { card, .. } => Some(card),
            _ => None,
        })
        .unwrap();
    let masked = mask_card(&lane.shared.core.exits, &card);
    assert!(!masked.fields[0].1.contains("vault"), "{:?}", masked.fields);
    assert!(masked.fields[0].1.contains("[redacted"));
}

#[tokio::test]
async fn the_live_preview_never_publishes_a_known_values_prefix() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut renderer = lane.shared.renderer();
    renderer.on_notification(
        "turn.started",
        &json!({"session_id": "s", "turn_id": "turn_prefix"}),
    );
    let prefix = &VALUE[..VALUE.len() - 1];
    let ops = renderer.on_notification(
        "model.delta",
        &json!({"turn_id": "turn_prefix", "loop_index": 0, "text": prefix}),
    );
    for op in ops.into_iter().chain(renderer.tick()) {
        lane.take(LaneMsg::Live(op));
    }
    lane.apply_live().await;
    let leaked = fake
        .messages(CHANNEL)
        .iter()
        .any(|m| m.content.contains(prefix));
    let ops = renderer.on_notification(
        "model.answered",
        &json!({"turn_id": "turn_prefix", "loop_index": 0, "text": VALUE}),
    );
    for op in ops {
        lane.take(LaneMsg::Live(op));
    }
    lane.apply_live().await;
    assert!(
        !leaked,
        "a later edit cannot recall the prefix already sent"
    );
    assert_eq!(last(&fake), "[redacted:courier_token]");
}

#[tokio::test]
async fn refolded_tool_inputs_are_masked_before_summary_clipping() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut renderer = lane.shared.renderer();
    let body = theseus_core::node::Body::ToolCall {
        tool_use_id: "u1".into(),
        tool: "fs.read".into(),
        wire_name: "fs_read".into(),
        input: json!({"path": format!("{}{}", "x".repeat(75), VALUE)}),
        assistant_node: "msg_1".into(),
        correlation_id: None,
        gate: Some(Box::new(
            serde_json::from_value(json!({"result": {"gate": "allow"}})).unwrap(),
        )),
    };
    let node = theseus_core::node::Node::tool_call("s", Some("old"), Some(0), body);
    renderer.rebuild(&[(0, node)]);
    let ops = renderer.on_notification("tool.ended", &json!({"session_id": "s", "turn_id": "old", "tool_use_id": "u1", "status": "ok", "duration_ms": 12}));
    for op in ops.into_iter().chain(renderer.tick()) {
        lane.take(LaneMsg::Live(op));
    }
    lane.apply_live().await;
    let sent = last(&fake);
    assert!(!sent.contains("vault"), "{sent}");
    assert!(sent.contains("[redacted"), "{sent}");
}

#[tokio::test]
async fn self_note_titles_are_masked_before_label_clipping() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    for i in 0..2 {
        let mut w = post("k:self", &format!("Choose {i}"));
        w.buttons = Buttons::SelfNote(vec![(
            "note1".into(),
            format!("{}{}", "x".repeat(60), VALUE),
        )]);
        lane.write(&w).await.unwrap();
        let components = fake
            .messages(CHANNEL)
            .pop()
            .unwrap()
            .components_json
            .to_string();
        assert!(!components.contains("vault"), "{components}");
        assert!(components.contains("[redacted"), "{components}");
    }
}

#[tokio::test]
async fn thinking_never_publishes_a_partial_known_value() {
    use crate::render::process::{Process, Shown};
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut process = Process::default().with_exits(lane.shared.core.exits.clone());
    let shown = Shown {
        tools: true,
        thinking: true,
    };
    let now = tokio::time::Instant::now();
    for (name, body) in [
        ("turn.started", json!({"session_id":"s", "turn_id":"think"})),
        (
            "model.thinking",
            json!({"turn_id":"think", "loop_index":0, "text": &VALUE[..VALUE.len()-1]}),
        ),
    ] {
        let e = theseus_protocol::Event::from_notification(name, &body)
            .unwrap()
            .unwrap();
        for op in process
            .on_event(&e, now, shown)
            .into_iter()
            .chain(process.tick(shown))
        {
            lane.take(LaneMsg::Live(op));
        }
        lane.apply_live().await;
    }
    assert!(!fake
        .messages(CHANNEL)
        .iter()
        .any(|m| m.content.contains("vault")));
}

#[tokio::test]
async fn approval_words_mask_before_the_command_line_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let core = lane.shared.core.clone();
    let session = theseus_core::session::SessionRecord::new(
        theseus_protocol::SessionKind::Conversation,
        None,
    );
    core.store
        .put_session(&session.session_id, &session)
        .unwrap();
    let mut action = core
        .outbox
        .to_operator(
            Some(&session.session_id),
            json!({"kind":"notice","text":"test"}),
        )
        .unwrap();
    action.tool = "proc.run".into();
    // A space inside the known value forces the plain-word cut to keep a prefix.
    let spaced = "vault token 4c8e1f7a92b3";
    core.secrets
        .hold("approval_token", Secret::new(spaced.into()));
    let input = json!({"argv": [format!("{}{}", "x".repeat(100), spaced)]});
    let node = theseus_core::node::Node::tool_call(
        &session.session_id,
        Some("turn_approval"),
        Some(0),
        theseus_core::node::Body::ToolCall {
            tool_use_id: "u1".into(),
            tool: "proc.run".into(),
            wire_name: "proc_run".into(),
            input: input.clone(),
            assistant_node: "msg_1".into(),
            correlation_id: Some(action.correlation_id.clone()),
            gate: None,
        },
    );
    core.store.append(&[node.record().unwrap()]).unwrap();
    let req = core
        .question_request(&action, Some(&node.id))
        .unwrap()
        .unwrap();
    assert_eq!(
        req.input, input,
        "the record and executable request remain raw"
    );
    let route = Route::Elsewhere {
        why: "answer in the terminal".into(),
    };
    let card = render::card(&req, &route, "");
    let texts = [
        card.content.clone(),
        render::card_note(&route, &card.line, "").unwrap(),
        render::settled(&Closed::default(), &card.line, false),
    ];
    for (n, text) in texts.iter().enumerate() {
        lane.write(&post(&format!("approval:{n}"), text))
            .await
            .unwrap();
        assert!(!last(&fake).contains("vault"), "{}", last(&fake));
    }
    assert!(req.plain.as_ref().unwrap().what.contains("[redacted:"));
}

#[tokio::test]
async fn approval_details_and_classic_mask_before_each_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut req = theseus_protocol::ConfirmRequest {
        tool: "proc.run".into(),
        input: json!({"argv": [format!("{}{}", "x".repeat(80), VALUE)]}),
        reason: format!("{}{}", "x".repeat(290), VALUE),
        resource: Some(format!("{}{}", "x".repeat(190), VALUE)),
        ..Default::default()
    };
    render::leaving::request(&lane.shared.core.exits, &mut req);
    let card = render::card(&req, &Route::Here, "");
    for (n, text) in [card.content, render::question_details(&req)]
        .iter()
        .enumerate()
    {
        lane.write(&post(&format!("details:{n}"), text))
            .await
            .unwrap();
        assert!(!last(&fake).contains("vault"), "{}", last(&fake));
        assert!(last(&fake).contains("[redacted:"), "{}", last(&fake));
    }
}

async fn clipped_outbox_text(kind: &str, field: &str, cut: usize) {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let mut body = json!({"kind": kind, "outcome": "complete", "short": "reef"});
    body[field] = json!(format!("{}{}", "x".repeat(cut - 10), VALUE));
    let a = lane
        .shared
        .core
        .outbox
        .post("", "", &lane.target, body)
        .unwrap();
    let plan = lane.plan(&a).await.unwrap();
    assert!(!plan.writes.is_empty());
    for w in plan.writes {
        lane.write(&w).await.unwrap();
    }
    assert!(!last(&fake).contains("vault"), "{}", last(&fake));
}

#[tokio::test]
async fn task_report_masks_before_its_cut() {
    clipped_outbox_text("report", "text", 1700).await;
}

#[tokio::test]
async fn turn_failed_masks_before_its_cut() {
    clipped_outbox_text("failed", "error", 600).await;
}

#[tokio::test]
async fn settled_closed_note_masks_before_its_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    lane.write(&post("closed-card", "waiting")).await.unwrap();
    let message = fake.messages(CHANNEL).pop().unwrap().id;
    let mut card = lane
        .shared
        .core
        .outbox
        .post("", "", &lane.target, json!({"kind":"card", "question":"q"}))
        .unwrap();
    card.state = ActionState::Succeeded;
    card.detail = Some(
        json!({"line":"a call", "messages":[{"key":"closed-card", "channel":CHANNEL.to_string(), "id":message.to_string()}]}),
    );
    lane.shared
        .core
        .store
        .append(&[theseus_store::NewRecord::json(
            theseus_store::kinds::OUTBOX,
            Some(&card.correlation_id),
            &card,
        )
        .unwrap()])
        .unwrap();
    let a = lane.shared.core.outbox.post("", "", &lane.target, json!({"kind":"settle", "card":card.correlation_id,"closed":{"how":"unknown", "note":format!("{}{}", "x".repeat(190), VALUE)}})).unwrap();
    let plan = lane.plan(&a).await.unwrap();
    assert!(!plan.writes.is_empty());
    for w in plan.writes {
        lane.write(&w).await.unwrap();
    }
    assert!(!last(&fake).contains("vault"), "{}", last(&fake));
}

#[tokio::test]
async fn stored_task_report_masks_before_its_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let text = format!("{}{}", "x".repeat(1690), VALUE);
    let node = theseus_core::node::Node::assistant(
        "s",
        "turn_report",
        0,
        theseus_core::node::Body::AssistantMessage {
            blocks: vec![json!({"type":"text", "text":text})],
            model: "fake".into(),
            provider: "fake".into(),
            stop_reason: None,
            usage: Default::default(),
            cost_usd: None,
            catalog_version: None,
            request_id: None,
            correlation_id: None,
            compilation_id: None,
            request_digest: None,
            effort: None,
        },
    );
    lane.shared
        .core
        .store
        .append(&[node.record().unwrap()])
        .unwrap();
    let a = lane
        .shared
        .core
        .outbox
        .post(
            "",
            "",
            &lane.target,
            json!({"kind":"report", "outcome":"complete", "short":"reef", "node":node.id}),
        )
        .unwrap();
    let plan = lane.plan(&a).await.unwrap();
    assert!(!plan.writes.is_empty());
    for w in plan.writes {
        lane.write(&w).await.unwrap();
    }
    assert!(!last(&fake).contains("vault"), "{}", last(&fake));
}

#[tokio::test]
async fn replayed_card_masks_pending_closed_note_before_its_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let core = lane.shared.core.clone();
    let session = theseus_core::session::SessionRecord::new(
        theseus_protocol::SessionKind::Conversation,
        None,
    );
    core.store
        .put_session(&session.session_id, &session)
        .unwrap();
    let mut question = core
        .outbox
        .to_operator(
            Some(&session.session_id),
            json!({"kind":"notice", "text":"test"}),
        )
        .unwrap();
    question.tool = "proc.run".into();
    question.state = ActionState::Cancelled;
    let node = theseus_core::node::Node::tool_call(
        &session.session_id,
        Some("turn_card"),
        Some(0),
        theseus_core::node::Body::ToolCall {
            tool_use_id: "u1".into(),
            tool: "proc.run".into(),
            wire_name: "proc_run".into(),
            input: json!({"argv":["pwd"]}),
            assistant_node: "msg_1".into(),
            correlation_id: Some(question.correlation_id.clone()),
            gate: None,
        },
    );
    core.store
        .append(&[
            node.record().unwrap(),
            theseus_store::NewRecord::json(
                theseus_store::kinds::ACTION,
                Some(&question.correlation_id),
                &question,
            )
            .unwrap(),
        ])
        .unwrap();
    core.outbox.post("", "", &lane.target, json!({"kind":"settle", "question":question.correlation_id, "closed":{"how":"unknown", "note":format!("{}{}", "x".repeat(190), VALUE)}})).unwrap();
    let a = core
        .outbox
        .post(
            "",
            "",
            &lane.target,
            json!({"kind":"card", "question":question.correlation_id, "node":node.id}),
        )
        .unwrap();
    let plan = lane.plan(&a).await.unwrap();
    assert!(!plan.writes.is_empty());
    for w in plan.writes {
        lane.write(&w).await.unwrap();
    }
    assert!(last(&fake).contains("Closed"), "{}", last(&fake));
    assert!(!last(&fake).contains("vault"), "{}", last(&fake));
}

#[tokio::test]
async fn lane_card_entry_masks_input_before_its_cut() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake, true);
    let core = lane.shared.core.clone();
    let session = theseus_core::session::SessionRecord::new(
        theseus_protocol::SessionKind::Conversation,
        None,
    );
    core.store
        .put_session(&session.session_id, &session)
        .unwrap();
    let mut question = core
        .outbox
        .to_operator(
            Some(&session.session_id),
            json!({"kind":"notice", "text":"test"}),
        )
        .unwrap();
    question.tool = "owner_ask".into();
    question.state = ActionState::Cancelled;
    let node = theseus_core::node::Node::tool_call(
        &session.session_id,
        Some("turn_card"),
        Some(0),
        theseus_core::node::Body::ToolCall {
            tool_use_id: "u1".into(),
            tool: "owner_ask".into(),
            wire_name: "proc_run".into(),
            input: json!({"question":format!("{}{}", "x".repeat(75), VALUE), "options":[{"label":"yes"}, {"label":"no"}]}),
            assistant_node: "msg_1".into(),
            correlation_id: Some(question.correlation_id.clone()),
            gate: None,
        },
    );
    core.store
        .append(&[
            node.record().unwrap(),
            theseus_store::NewRecord::json(
                theseus_store::kinds::ACTION,
                Some(&question.correlation_id),
                &question,
            )
            .unwrap(),
        ])
        .unwrap();
    let a = core
        .outbox
        .post(
            "",
            "",
            &lane.target,
            json!({"kind":"card", "question":question.correlation_id, "node":node.id}),
        )
        .unwrap();
    let plan = lane.plan(&a).await.unwrap();
    assert!(!plan.writes.is_empty());
    for w in plan.writes {
        lane.write(&w).await.unwrap();
    }
    assert!(!last(&fake).is_empty());
    assert!(!last(&fake).contains("vau"), "{}", last(&fake));
}

#[tokio::test]
async fn catchup_masks_notice_before_fold_cut_r4() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = crate::runtime::tests::core_with(d.path(), SecretBoard::empty(), |c| {
        c.discord.rest_proxy = Some(fake.addr.clone());
        c.discord.silent = vec![theseus_core::config::discord::Category::Notices];
    });
    core.secrets
        .hold("display_token", Secret::new(VALUE.into()));
    let mut lane = Lane::new(
        crate::runtime::shared_for_tests(&core),
        format!("discord:channel:{CHANNEL}"),
        "channel",
        "reef".into(),
        Some(CHANNEL),
        None,
    );
    lane.catchup.begin(0);
    for n in 0..3 {
        lane.shared
            .core
            .outbox
            .post(
                "",
                &format!("fold_{n}"),
                &lane.target,
                json!({"kind":"notice", "text":format!("{}{}", "x".repeat(115), VALUE)}),
            )
            .unwrap();
    }
    lane.catch_up().await.unwrap();
    let text = last(&fake);
    assert!(!text.contains("vau"), "{text}");
    assert!(text.contains("[red"), "{text}");
}
