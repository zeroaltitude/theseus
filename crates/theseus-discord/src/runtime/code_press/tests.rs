use serde_json::json;
use theseus_protocol::{ConfirmPreview, ConfirmRequest};
use twilight_model::application::interaction::InteractionData;

use super::*;
use crate::runtime::tests_exits_r3::*;

fn hidden() -> Hidden {
    code::of(&request("run-1")).unwrap()
}

fn request(id: &str) -> ConfirmRequest {
    ConfirmRequest {
        correlation_id: id.into(),
        tool: "proc.run".into(),
        may_answer: Some(true),
        preview: Some(ConfirmPreview {
            kind: ConfirmPreview::COMMAND.into(),
            body: "trim --all sails\nin /srv/harbour".into(),
        }),
        ..Default::default()
    }
}

fn ids(parts: &[Component]) -> Vec<String> {
    let v = serde_json::to_value(parts).unwrap();
    v2::custom_ids(v.as_array().unwrap())
}

/// Shown and hidden again, the classic card and the V2 one are what they were, and the buttons that answer never change.
#[test]
fn a_press_turns_the_card_round_and_leaves_its_other_buttons() {
    let rows = beside(
        crate::runtime::confirm_buttons("run-1"),
        "run-1",
        "Show code",
    );
    let own = ["confirm:approve:run-1", "confirm:decline:run-1"];
    assert_eq!(ids(&rows), [own[0], own[1], "code:o:run-1"]);
    let open = turn(("the card", &rows), "run-1", (true, &hidden())).unwrap();
    let text = open.content.unwrap();
    assert!(
        text.contains("```sh\ntrim --all sails\nin /srv/harbour\n```"),
        "{text}"
    );
    assert_eq!(ids(&open.parts), [own[0], own[1], "code:c:run-1"]);
    let shut = turn((&text, &open.parts), "run-1", (false, &hidden())).unwrap();
    assert_eq!(
        (shut.content.as_deref(), &shut.parts),
        (Some("the card"), &rows)
    );

    let last = [(id("run-1", true), "Show code")];
    let card = crate::render::card_v2::waiting("run-1", "the card", &[], &last);
    let parts: Vec<Component> = serde_json::from_value(card.into()).unwrap();
    let open = turn(("", &parts), "run-1", (true, &hidden())).unwrap();
    assert!(open.content.is_none());
    let v = serde_json::to_value(&open.parts).unwrap();
    assert!(
        v2::texts(v.as_array().unwrap())[0].contains("trim --all sails"),
        "{v}"
    );
    assert_eq!(ids(&open.parts), ["code:c:run-1"]);
    let shut = turn(("", &open.parts), "run-1", (false, &hidden())).unwrap();
    assert_eq!(shut.parts, parts);
}

/// With five buttons in its last row a card gets another row.
#[test]
fn the_button_finds_a_row_with_room() {
    let five: Vec<String> = (0..5).map(|i| format!("Option {i}")).collect();
    let rows = beside(
        crate::runtime::ask_buttons("run-1", &five),
        "run-1",
        "Show code",
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(parse("code:o:run-1"), Some(("run-1".into(), true)));
    assert_eq!(parse("code:c:run-1"), Some(("run-1".into(), false)));
    for no in ["code:x:run-1", "code:o:", "confirm:approve:run-1"] {
        assert_eq!(parse(no), None, "{no}");
    }
}

/// A press by `user` on a card of `req`, whose question reads as it is given: the message after it, and what was answered.
async fn pressed(user: &str, req: &ConfirmRequest) -> theseus_sim::fake_discord::Reply {
    let (_dir, _core, fake, shared) = rig();
    let rows = beside(
        crate::runtime::confirm_buttons("run-1"),
        "run-1",
        "Show code",
    );
    let made = shared
        .http
        .create_message(twilight_model::id::Id::new(42))
        .content("the card")
        .components(&rows)
        .await;
    let mut i = interaction();
    i.kind = twilight_model::application::interaction::InteractionType::MessageComponent;
    let press = json!({"custom_id": "code:o:run-1", "component_type": 2});
    i.data = Some(InteractionData::MessageComponent(
        serde_json::from_value(press).unwrap(),
    ));
    let mut m = made.unwrap().model().await.unwrap();
    m.content = "the card".into();
    m.components = rows;
    i.message = Some(m);
    let hold = crate::rpc_client::slow_once(method::CONFIRM_LIST, user, json!({"confirms": [req]}));
    hold.release.notify_one();
    let origin = serde_json::from_value(json!({"user_id": user, "channel_id": "42"})).unwrap();
    assert!(
        shared
            .notice_press(&i, "code:o:run-1", "x", Some(origin))
            .await
    );
    let mut all = fake.replies();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

/// Someone whose answer would not count is told so alone, and shown nothing; so is a press on a question that is over.
#[tokio::test]
async fn only_an_owner_is_shown_the_code() {
    let ok = pressed("code-owner", &request("run-1")).await;
    assert!(
        ok.content.as_deref().unwrap().contains("trim --all sails"),
        "{ok:?}"
    );
    let no = ConfirmRequest {
        may_answer: Some(false),
        ..request("run-1")
    };
    for (user, req, want) in [
        ("code-other", no, NOT_YOURS),
        ("code-late", request("run-2"), OVER),
    ] {
        let r = pressed(user, &req).await;
        assert_eq!(r.content.as_deref(), Some(want), "{r:?}");
    }
}
