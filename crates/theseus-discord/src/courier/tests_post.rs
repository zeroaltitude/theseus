//! A GitHub act's card through the courier (issue 93): the question's preview is built by the
//! core from the waiting call's own input, and a reply too long for the card's message is sent
//! first, whole, as messages of its own; the card with its buttons comes after them, last, and
//! is the one message that pings.

use serde_json::json;
use theseus_core::secrets::SecretBoard;
use theseus_sim::fake_discord::FakeDiscord;

use super::tests_bound::CHANNEL;
use super::*;

/// The owner, as `[places] owner` names him: his DM is private, so the card goes here.
const OWNER: u64 = 900_000_000_000_000_093;

/// A lane on the owner's DM, and a waiting question for one call of `tool` with `input`: the
/// plan of its card.
async fn card_plan(dir: &std::path::Path, tool: &str, input: serde_json::Value) -> Plan {
    let fake = FakeDiscord::start();
    let core = crate::runtime::tests::core_with(dir, SecretBoard::empty(), |c| {
        c.discord.rest_proxy = Some(fake.addr.clone());
        c.places.owner = Some(vec![format!("discord:{OWNER}")]);
    });
    let shared = crate::runtime::shared_for_tests(&core);
    let target = format!("discord:dm:{OWNER}");
    let mut lane = Lane::new(
        shared,
        target.clone(),
        "dm",
        "DM".into(),
        Some(CHANNEL),
        None,
    );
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
            json!({"kind":"notice", "text":"a question"}),
        )
        .unwrap();
    question.tool = tool.into();
    // A question that still waits for the owner's answer.
    question.state = ActionState::Planned;
    question.confirm = None;
    let node = theseus_core::node::Node::tool_call(
        &session.session_id,
        Some("turn_card"),
        Some(0),
        theseus_core::node::Body::ToolCall {
            tool_use_id: "u1".into(),
            tool: tool.into(),
            wire_name: tool.replace('.', "_"),
            input,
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
            &target,
            json!({"kind":"card", "question":question.correlation_id, "node":node.id}),
        )
        .unwrap();
    lane.plan(&a).await.unwrap()
}

/// A 5,000-character reply: its words go first, whole and silent, each under Discord's limit;
/// the card with its buttons is the last message and the only one that pings.
#[tokio::test]
async fn a_long_replys_words_go_first_and_the_card_with_its_buttons_last() {
    let d = tempfile::tempdir().unwrap();
    let text: String = "Fixed: the import runs first, @everyone. ```ok``` café 漢字\n"
        .chars()
        .cycle()
        .take(5_000)
        .collect();
    let input = json!({"repo": "tidewater/harbor-ops", "pr": 7, "thread": "PRRT_a", "body": text});
    let plan = card_plan(d.path(), "github.thread_reply", input).await;
    let (card, parts) = plan.writes.split_last().expect("writes");
    assert!(parts.len() >= 3, "{} parts", parts.len());
    for p in parts {
        assert!(p.key.starts_with(render::settings::PART_KEY), "{}", p.key);
        assert_eq!(p.buttons, Buttons::Keep, "{}", p.key);
        assert!(!p.ping, "{}", p.key);
        assert!(render::post::units(&p.content) <= 2_000, "{}", p.content);
        assert!(!p.content.contains("@everyone") && !p.content.contains("```"));
    }
    assert!(card.key.starts_with("confirm:"), "{}", card.key);
    assert_ne!(card.buttons, Buttons::Keep, "the card carries the buttons");
    assert!(
        card.content.contains("just above this card"),
        "{}",
        card.content
    );
    // Every character is in the parts: each quote row's text, read back, is the body.
    let rows: String = parts
        .iter()
        .flat_map(|p| p.content.lines())
        .filter_map(|l| l.strip_prefix("> "))
        .map(|r| r.replace('\u{200b}', ""))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(rows, text);
}

/// A short reply is one message: the card, its words quoted in it.
#[tokio::test]
async fn a_short_replys_card_is_one_message_with_its_words() {
    let d = tempfile::tempdir().unwrap();
    let input = json!({"repo": "tidewater/harbor-ops", "pr": 7, "thread": "PRRT_a",
        "body": "Renamed in the next commit."});
    let plan = card_plan(d.path(), "github.thread_reply", input).await;
    assert_eq!(plan.writes.len(), 1, "one message");
    let c = &plan.writes[0];
    assert!(
        c.content.contains("> Renamed in the next commit."),
        "{}",
        c.content
    );
    assert!(
        c.content
            .contains("**reply** as you on tidewater/harbor-ops#7, in review thread `PRRT_a`"),
        "{}",
        c.content
    );
}
